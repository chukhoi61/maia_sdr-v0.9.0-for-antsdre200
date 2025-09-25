//! Spectrometer.
//!
//! This module is used for the control of the spectrometer included in the Maia
//! SDR FPGA IP core.

use crate::{app::AppState, fpga::InterruptWaiter};
use anyhow::Result;
use bytes::Bytes;
use maia_json::SpectrometerMode;
use std::sync::Mutex;
use tokio::sync::broadcast;

// Used to obtain values in dB which are positive
const BASE_SCALE: f32 = 4e6;
const DEFAULT_FFT_SIZE: u32 = 4096;
/// Spectrometer.
///
/// This struct waits for interrupts from the spectrometer in the FPGA IP core,
/// reads the spectrum data, transforms it from `u64` to `f32` format, and sends
/// it (serialized into [`Bytes`]) into a [`tokio::sync::broadcast::Sender`].
#[derive(Debug)]
pub struct Spectrometer {
    state: AppState,
    sender: broadcast::Sender<Bytes>,
    interrupt: InterruptWaiter,
}

/// Spectrometer configuration setter.
///
/// This struct gives shared access to getters and setters for the spectrometer
/// sample rate and mode. It is used to update the sample rate and mode from
/// other parts of the code.
#[derive(Debug)]
pub struct SpectrometerConfig(Mutex<Config>);

#[derive(Debug, Clone)]
struct Config {
    samp_rate: f32,
    mode: SpectrometerMode,
    fft_size: u32,
}

impl Spectrometer {
    /// Creates a new spectrometer struct.
    ///
    /// The `interrupt` parameter should correspond to the [`InterruptWaiter`]
    /// corresponding to the spectrometer. Each spectra received from the FPGA
    /// is sent to the `sender`.
    pub fn new(
        state: AppState,
        interrupt: InterruptWaiter,
        sender: broadcast::Sender<Bytes>,
    ) -> Spectrometer {
        Spectrometer {
            state,
            interrupt,
            sender,
        }
    }

    /// Runs the spectrometer.
    ///
    /// This function only returns if there is an error. The function should be
    /// run concurrently with the rest of the application for the spectrometer
    /// to work.
    #[tracing::instrument(name = "spectrometer", skip_all)]

    pub async fn run(self) -> Result<()> {
        loop {
            // chờ IRQ từ FPGA
            self.interrupt.wait().await;

            let (samp_rate, mode) = self.state.spectrometer_config().samp_rate_mode();
            let num_integrations = {
                let ip_core = self.state.ip_core().lock().unwrap();
                ip_core.spectrometer_number_integrations() as f32
            };
            let scale = match mode {
                SpectrometerMode::Average => BASE_SCALE / (num_integrations * samp_rate),
                SpectrometerMode::PeakDetect => BASE_SCALE / samp_rate,
            };

            // Ghi log “nhẹ”
            // {
            //     let ip_core = self.state.ip_core().lock().unwrap();
            //     tracing::trace!(
            //         last_buffer = ip_core.spectrometer_last_buffer(),
            //         samp_rate,
            //         num_integrations,
            //         scale
            //     );
            // }

            // Rút các buffer ra dần: MỖI LẦN chỉ giữ khóa đủ để lấy 1 buffer rồi thả ra
            loop {
                // 1) Lấy 1 buffer (nếu có) & copy ra Vec<u64> rồi drop lock
                let maybe_vec64: Option<Vec<u64>> = {
                    let mut ip_core = self.state.ip_core().lock().unwrap();
                    let mut it = ip_core.get_spectrometer_buffers();
                    it.next().map(|buf_u64| buf_u64.to_vec())
                };

                // 2) Hết buffer mới => thoát vòng xử lý đợt IRQ này
                let vec64 = match maybe_vec64 {
                    Some(v) => v,
                    None => break,
                };

                // 3) Chuyển sang f32 + gửi (không giữ khóa)
                if self.sender.receiver_count() > 0 {
                    let bytes = Self::buffer_u64fp_to_f32(&vec64, scale);
                    let _ = self.sender.send(bytes);
                }

                // 4) Nhường CPU cho HTTP/IO task khác
                tokio::task::yield_now().await;
            }
        }
    }


    fn buffer_u64fp_to_f32(buffer: &[u64], scale: f32) -> Bytes {
        // The spectrometer output is in "floating point" format with an
        // exponent that occupies the 8 MSBs of the 64 value and represents
        // powers of 4, and a mantissa that occupies the LSBs. The way to parse
        // this representation is to separate the exponent and the mantissa and
        // to shift left the mantissa by 2 times the exponent places.

        // TODO: optimize using Neon
        buffer
            .iter()
            .flat_map(|&x| {
                let exponent = (x >> 56) as u8;
                let value = x & ((1u64 << 56) - 1);
                let y = value << (2 * exponent);
                let z = y as f32 * scale;
                z.to_ne_bytes().into_iter()
            })
            .collect()
    }
}

impl SpectrometerConfig {
    /// Creates a new spectrometer configuration object.
    fn new() -> SpectrometerConfig {
        SpectrometerConfig(Mutex::new(Config {
            samp_rate: 0.0,
            mode: SpectrometerMode::Average,
            fft_size: DEFAULT_FFT_SIZE,
        }))
    }

    /// Returns the spectrometer sample rate.
    ///
    /// The units are samples per second.
    pub fn samp_rate(&self) -> f32 {
        self.0.lock().unwrap().samp_rate
    }

    /// Returns the spectrometer mode.
    pub fn mode(&self) -> SpectrometerMode {
        self.0.lock().unwrap().mode
    }
    pub fn fft_size(&self) -> u32 {
        self.0.lock().unwrap().fft_size
    }

    /// Sets the FFT size (number of bins).
    pub fn set_fft_size(&self, fft_size: u32) {
        self.0.lock().unwrap().fft_size = fft_size;
    }
    /// Returns the spectrometer sample rate and mode
    pub fn samp_rate_mode(&self) -> (f32, SpectrometerMode) {
        let conf = self.0.lock().unwrap();
        (conf.samp_rate, conf.mode)
    }

    /// Sets the spectrometer sample rate.
    ///
    /// Updates the spectrometer sample rate to the value give, in units of
    /// samples per second.
    pub fn set_samp_rate(&self, samp_rate: f32) {
        self.0.lock().unwrap().samp_rate = samp_rate;
    }

    /// Sets the spectrometer mode.
    pub fn set_mode(&self, mode: SpectrometerMode) {
        self.0.lock().unwrap().mode = mode;
    }

    /// Sets the spectrometer sample rate and mode.
    pub fn set_samp_rate_mode(&self, samp_rate: f32, mode: SpectrometerMode) {
        let mut conf = self.0.lock().unwrap();
        conf.samp_rate = samp_rate;
        conf.mode = mode;
    }
}

impl Default for SpectrometerConfig {
    fn default() -> SpectrometerConfig {
        SpectrometerConfig::new()
    }
}
