//! Maia SDR FPGA IP core.

use crate::rxbuffer::RxBuffer;
use crate::uio::{Mapping, Uio};
use anyhow::{Context, Result};
use std::sync::Arc;
use tokio::sync::Notify;

const DEFAULT_FFT_SIZE: u32 = 4096;

/// Maia SDR FPGA IP core.
#[derive(Debug)]
pub struct IpCore {
    registers: Registers,
    phys_addr: usize,
    spectrometer: Dma,
    spectrometer_integrations: u32,
    spectrometer_mode: maia_json::SpectrometerMode,
    spectrometer_input: maia_json::SpectrometerInput,
    spectrometer_fft_size: u32,
    ddc_config: maia_json::PutDDCConfig,
    ddc_enabled: bool,
}

/// Interrupt waiter.
#[derive(Debug)]
pub struct InterruptWaiter {
    notify: Arc<Notify>,
}

/// Interrupt handler.
#[derive(Debug)]
pub struct InterruptHandler {
    uio: Uio,
    registers: Registers,
    notify_spectrometer: Arc<Notify>,
    notify_recorder: Arc<Notify>,
}

#[derive(Debug)]
struct Dma {
    buffer: RxBuffer,
    last_written: Option<usize>,
    num_buffers_mask: usize,
}

pub struct NewBuffers<'a> {
    base: *const u8,
    bufsize: usize,
    mask: usize,
    cur: usize,
    end: usize,
    first: bool,
    rb: *const RxBuffer,
    _pd: std::marker::PhantomData<&'a RxBuffer>,
}

#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
struct Version {
    major: u8,
    minor: u8,
    bugfix: u8,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{}.{}.{}", self.major, self.minor, self.bugfix)
    }
}

#[derive(Debug)]
struct Registers(Mapping);

impl std::ops::Deref for Registers {
    type Target = maia_pac::maia_sdr::RegisterBlock;
    fn deref(&self) -> &Self::Target {
        unsafe { &*(self.0.addr() as *const maia_pac::maia_sdr::RegisterBlock) }
    }
}

unsafe impl Send for Registers {}

fn default_ddc_config() -> maia_json::PutDDCConfig {
    let input_samp_rate = 61.44e6;
    crate::ddc::make_design(
        &maia_json::PutDDCDesign {
            frequency: 0.0,
            decimation: 20,
            transition_bandwidth: None,
            passband_ripple: None,
            stopband_attenuation_db: None,
            stopband_one_over_f: None,
        },
        input_samp_rate,
    )
    .unwrap()
}

// FIR coefficient setting macro (giữ nguyên)
macro_rules! impl_set_ddc_fir {
    ($func:ident, $addr_offset:expr, $do_fold:expr, $decimation_reg:ident, $op_reg:ident, $odd_reg:ident) => {
        fn $func(
            &self,
            coefficients: &[i32],
            decimation: usize,
            input_samp_rate: f64,
        ) -> Result<()> {
            use crate::ddc::constants;
            const MIN_COEFF: i32 = -(1 << (constants::COEFFICIENT_BITS - 1));
            const MAX_COEFF: i32 = (1 << (constants::COEFFICIENT_BITS - 1)) - 1;
            
            if coefficients.iter().any(|c| !(MIN_COEFF..=MAX_COEFF).contains(c)) {
                anyhow::bail!("FIR coefficient out of range");
            }
            if !(2..=constants::MAX_DECIMATION).contains(&decimation) {
                anyhow::bail!("decimation out of range");
            }
            if coefficients.is_empty() {
                anyhow::bail!("no coefficients specified");
            }
            
            let operations = (coefficients.len() + decimation - 1) / decimation;
            let odd_operations = operations % 2 == 1;
            let operations = if $do_fold { (operations + 1) / 2 } else { operations };
            
            if operations > constants::MAX_OPERATIONS {
                anyhow::bail!("coefficient list too long (too many operations)");
            }
            if operations as f64 * input_samp_rate > constants::CLOCK_FREQUENCY {
                anyhow::bail!("coefficient list too long (too many operations for input sample rate)");
            }
            
            const ADDR_OFFSET: usize = $addr_offset;
            const NUM_ADDR: usize = if $do_fold { 
                constants::MAX_COEFFICIENTS_4DSP 
            } else { 
                constants::MAX_COEFFICIENTS_2DSP 
            };
            
            if operations * decimation > NUM_ADDR {
                anyhow::bail!("coefficient list too long (does not fit in BRAM)");
            }

            for addr in 0..NUM_ADDR {
                let (off, fold) = if $do_fold && addr >= NUM_ADDR / 2 { 
                    (1, NUM_ADDR / 2) 
                } else { 
                    (0, 0) 
                };
                let k = (addr - fold) / operations;
                let coeff = if k >= decimation {
                    0
                } else {
                    let j = (addr - fold) % operations;
                    const FOLD_MULT: usize = if $do_fold { 2 } else { 1 };
                    let n = (FOLD_MULT * j + off) * decimation + (decimation - 1 - k);
                    coefficients.get(n).map_or(0, |c| *c)
                };
                let waddr = u16::try_from(addr + ADDR_OFFSET).unwrap();
                self.registers.ddc_coeff_addr().modify(|_, w| unsafe { 
                    w.coeff_waddr().bits(waddr) 
                });
                self.registers.ddc_coeff().modify(|_, w| unsafe { 
                    w.coeff_wren().bit(true).coeff_wdata().bits(coeff as u32) 
                });
            }
            
            let dec = u8::try_from(decimation).unwrap();
            self.registers.ddc_decimation().modify(|_, w| unsafe { 
                w.$decimation_reg().bits(dec) 
            });
            let opm1 = u8::try_from(operations - 1).unwrap();
            self.registers.ddc_control().modify(|_, w| unsafe {
                let w = w.$op_reg().bits(opm1);
                if $do_fold { w.$odd_reg().bit(odd_operations) } else { w }
            });
            Ok(())
        }
    };
}

impl IpCore {
    /// Opens the FPGA IP core.
    /// 
    /// SIMPLIFIED: 
    /// - Không reset IP core
    /// - BẬT IQStream một lần duy nhất
    /// - Để RTL tự auto-gate theo DDC status
    pub async fn take() -> Result<(IpCore, InterruptHandler)> {
        let uio = Uio::from_name("maia-sdr")
            .await
            .context("failed to open maia-sdr UIO")?;
        let mapping = uio
            .map_mapping(0)
            .await
            .context("failed to map maia-sdr UIO")?;
        let phys_addr = uio.map_addr(0).await?;
        let spectrometer = Dma::new("maia-sdr-spectrometer")
            .await
            .context("failed to open maia-sdr-spectrometer DMA buffer")?;
        let interrupt_registers = Registers(mapping.clone());

        let mut ip_core = IpCore {
            registers: Registers(mapping),
            phys_addr,
            spectrometer,
            spectrometer_input: maia_json::SpectrometerInput::AD9361,
            spectrometer_integrations: 0,
            spectrometer_mode: maia_json::SpectrometerMode::Average,
            spectrometer_fft_size: DEFAULT_FFT_SIZE,
            ddc_config: default_ddc_config(),
            ddc_enabled: false,
        };

        // Log khi mở device
        ip_core.log_open().await?;
        ip_core.check_product_id()?;

        // --- Reset IP core để chắc chắn mọi logic về trạng thái chuẩn ---
        ip_core.set_sdr_reset(true);
        std::thread::sleep(std::time::Duration::from_millis(10));
        ip_core.set_sdr_reset(false);

        // --- Cấu hình spectrometer ---
        ip_core.spectrometer_integrations = ip_core
            .registers
            .spectrometer()
            .read()
            .num_integrations()
            .bits()
            .into();

        ip_core.set_spectrometer_input(
            if ip_core.registers.spectrometer().read().use_ddc_out().bit() {
                maia_json::SpectrometerInput::DDC
            } else {
                maia_json::SpectrometerInput::AD9361
            },
            0.0,
        )?;

        ip_core.spectrometer_mode =
            if ip_core.registers.spectrometer().read().peak_detect().bit() {
                maia_json::SpectrometerMode::PeakDetect
            } else {
                maia_json::SpectrometerMode::Average
            };

        // --- Re-init DDC ---
        let ddc_conf = default_ddc_config();
        ip_core.set_ddc_config(&ddc_conf, 0.0)?;
        ip_core.set_ddc_enable(true);
        ip_core.ddc_enabled = true;

        // Chờ DDC ổn định vài ms để có strobe
        std::thread::sleep(std::time::Duration::from_millis(10));

        // --- Re-init IQStream ---
        ip_core.set_iqstream_enable(false);         // clear trước
        ip_core.set_iqstream_use_ddc_out(true);     // chọn đầu ra DDC
        ip_core.set_iqstream_enable(true);          // bật lại

        // --- Log trạng thái IQStream ---
        let (en, use_ddc, lb) = ip_core.iqstream_status();
        let cnt = ip_core.iqstream_strobe_count();
        tracing::info!(
            "IQStream init (post-reset): enable={}, use_ddc_out={}, last_buffer={}, strobe_count={}, ddc_enabled={}",
            en, use_ddc, lb, cnt, ip_core.ddc_enabled
        );

        // --- Done: tạo interrupt handler ---
        let interrupt_handler = InterruptHandler::new(uio, interrupt_registers);

        // Spawn task để log strobe_count định kỳ cho debug
        let regs = ip_core.registers;
        tokio::spawn(async move {
            loop {
                let cnt_now = regs.sdr().read().iqstream_count().strobe_count().bits();
                tracing::debug!("IQStream strobe_count={}", cnt_now);
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        });

        Ok((ip_core, interrupt_handler))
    }
    fn version_struct(&self) -> Version {
        let version = self.registers.version().read();
        Version {
            major: version.major().bits(),
            minor: version.minor().bits(),
            bugfix: version.bugfix().bits(),
        }
    }

    pub fn version(&self) -> String {
        format!("{}", self.version_struct())
    }

    fn check_product_id(&self) -> Result<()> {
        const PRODUCT_ID: &[u8; 4] = b"maia";
        let product_id = unsafe {
            std::slice::from_raw_parts(
                self.registers.0.addr() as *const u8,
                PRODUCT_ID.len(),
            )
        };
        if product_id != PRODUCT_ID {
            anyhow::bail!("wrong product ID {:#02x?}", product_id);
        }
        Ok(())
    }

    fn set_sdr_reset(&self, value: bool) {
        self.registers.control().modify(|_, w| w.sdr_reset().bit(value))
    }

    async fn log_open(&self) -> Result<()> {
        tracing::info!(
            "opened Maia SDR IP core version {} at physical address {:#08x}",
            self.version_struct(),
            self.phys_addr
        );
        Ok(())
    }

    // ---------- IQStream helpers ----------
    pub fn iqstream_last_buffer(&self) -> usize {
        self.registers.iqstream().read().last_buffer().bits().into()
    }

    /// Đọc bộ đếm strobe (RO 32-bit) từ thanh ghi iqstream_count (0x3C).
    pub fn iqstream_strobe_count(&self) -> u32 {
        self.registers.iqstream_count().read().strobe_count().bits()
    }

    /// Đọc trạng thái IQ streamer (enable, chọn nguồn, chỉ số last_buffer)
    pub fn iqstream_status(&self) -> (bool, bool, usize) {
        let r = self.registers.iqstream().read();
        let en = r.enable().bit();
        let use_ddc = r.source_ddc().bit();
        let lb: usize = r.last_buffer().bits().into();
        (en, use_ddc, lb)
    }

    /// Bật/tắt IQ streamer (DMA ghi vòng về vùng iqstream trong DDR).
    pub fn set_iqstream_enable(&self, enable: bool) {
        self.registers.iqstream().modify(|_, w| w.enable().bit(enable));
    }

    /// Chọn nguồn cho IQ streamer: AD9361 (false) hoặc DDC (true).
    pub fn set_iqstream_use_ddc_out(&self, use_ddc: bool) {
        self.registers.iqstream().modify(|_, w| w.source_ddc().bit(use_ddc));
    }

    // ---------- Spectrometer ----------
    pub fn spectrometer_last_buffer(&self) -> usize {
        self.registers.spectrometer().read().last_buffer().bits().into()
    }

    pub fn spectrometer_input(&self) -> maia_json::SpectrometerInput {
        self.spectrometer_input
    }

    pub fn spectrometer_input_frequency_offset(&self) -> f64 {
        match self.spectrometer_input() {
            maia_json::SpectrometerInput::AD9361 => 0.0,
            maia_json::SpectrometerInput::DDC => self.ddc_frequency(),
        }
    }

    pub fn spectrometer_input_decimation(&self) -> usize {
        match self.spectrometer_input() {
            maia_json::SpectrometerInput::AD9361 => 1,
            maia_json::SpectrometerInput::DDC => self.ddc_decimation(),
        }
    }

    pub fn spectrometer_number_integrations(&self) -> u32 {
        self.spectrometer_integrations
    }

    pub fn spectrometer_mode(&self) -> maia_json::SpectrometerMode {
        self.spectrometer_mode
    }

    pub fn spectrometer_fft_size(&self) -> u32 {
        self.spectrometer_fft_size
    }

    pub fn set_spectrometer_fft_size(&mut self, size: u32) -> Result<()> {
        self.spectrometer_fft_size = size;
        Ok(())
    }

    pub fn set_spectrometer_input(
        &mut self,
        input: maia_json::SpectrometerInput,
        input_samp_freq: f64,
    ) -> Result<()> {
        let use_ddc = matches!(input, maia_json::SpectrometerInput::DDC);

        if use_ddc {
            let max_samp_freq = self.ddc_config_summary(input_samp_freq).max_input_sampling_frequency;
            if input_samp_freq > max_samp_freq {
                anyhow::bail!(
                    "cannot set spectrometer input to DDC: current DDC input sampling frequency {input_samp_freq} is greater than maximum DDC sample rate {max_samp_freq}"
                );
            }
        }

        // === SIMPLIFIED: Chỉ điều khiển spectrometer và DDC ===
        // Chọn nguồn cho spectrometer
        self.registers.spectrometer().modify(|_, w| w.use_ddc_out().bit(use_ddc));

        // Bật/tắt DDC core
        self.set_ddc_enable(use_ddc);

        // === BỎ IQStream control - để RTL tự gate ===
        // IQStream đã được bật trong init, RTL sẽ tự gate theo ddc_enabled signal

        self.spectrometer_input = input;
        Ok(())
    }

    pub fn set_spectrometer_number_integrations(&mut self, value: u32) -> Result<()> {
        const WIDTH: u8 = maia_pac::maia_sdr::spectrometer::NumIntegrationsW::<
            maia_pac::maia_sdr::spectrometer::SpectrometerSpec,
        >::WIDTH;
        if !(1..1 << WIDTH).contains(&value) {
            anyhow::bail!("invalid number of integrations: {}", value);
        }
        unsafe {
            self.registers.spectrometer().modify(|r, w| {
                let abort = u32::from(r.num_integrations().bits()) > value;
                w.num_integrations().bits(value as _).abort().bit(abort)
            })
        };
        self.spectrometer_integrations = value;
        Ok(())
    }

    pub fn set_spectrometer_mode(&mut self, mode: maia_json::SpectrometerMode) {
        let peak_detect = matches!(mode, maia_json::SpectrometerMode::PeakDetect);
        self.registers.spectrometer().modify(|_, w| w.peak_detect().bit(peak_detect));
        self.spectrometer_mode = mode;
    }

    pub fn get_spectrometer_buffers(&mut self) -> impl Iterator<Item = &[u64]> {
        self.spectrometer
            .get_new_buffers(self.spectrometer_last_buffer())
            .map(|buff| unsafe {
                std::slice::from_raw_parts(
                    buff.as_ptr() as *const u64,
                    buff.len() / std::mem::size_of::<u64>(),
                )
            })
    }

    // ---------- DDC ----------
    fn set_ddc_enable(&mut self, enable: bool) {
        self.registers.ddc_control().modify(|_, w| w.enable_input().bit(enable));
        self.ddc_enabled = enable;
    }

    pub fn ddc_config(&self, input_sampling_frequency: f64) -> maia_json::DDCConfig {
        let summary = self.ddc_config_summary(input_sampling_frequency);
        maia_json::DDCConfig {
            enabled: summary.enabled,
            frequency: summary.frequency,
            decimation: summary.decimation,
            input_sampling_frequency: summary.input_sampling_frequency,
            output_sampling_frequency: summary.output_sampling_frequency,
            max_input_sampling_frequency: summary.max_input_sampling_frequency,
            fir1: self.ddc_config.fir1.clone(),
            fir2: self.ddc_config.fir2.clone(),
            fir3: self.ddc_config.fir3.clone(),
        }
    }

    pub fn ddc_config_summary(&self, input_sampling_frequency: f64) -> maia_json::DDCConfigSummary {
        use crate::ddc::constants;
        
        let n = self.ddc_config.fir1.coefficients.len();
        let d = usize::try_from(self.ddc_config.fir1.decimation).unwrap();
        let operations = ((n + d - 1) / d + 1) / 2;
        let mut max_input_sampling_frequency = constants::CLOCK_FREQUENCY / operations as f64;
        let mut decimation = d;
        
        if let Some(fir) = &self.ddc_config.fir2 {
            let n = fir.coefficients.len();
            let d = usize::try_from(fir.decimation).unwrap();
            let operations = (n + d - 1) / d;
            max_input_sampling_frequency = max_input_sampling_frequency.min(
                constants::CLOCK_FREQUENCY * decimation as f64 / operations as f64,
            );
            decimation *= d;
        }
        
        if let Some(fir) = &self.ddc_config.fir3 {
            let n = fir.coefficients.len();
            let d = usize::try_from(fir.decimation).unwrap();
            let operations = ((n + d - 1) / d + 1) / 2;
            max_input_sampling_frequency = max_input_sampling_frequency.min(
                constants::CLOCK_FREQUENCY * decimation as f64 / operations as f64,
            );
            decimation *= d;
        }
        
        maia_json::DDCConfigSummary {
            enabled: self.ddc_enabled,
            frequency: self.ddc_frequency(),
            decimation: u32::try_from(decimation).unwrap(),
            input_sampling_frequency,
            output_sampling_frequency: input_sampling_frequency / decimation as f64,
            max_input_sampling_frequency,
        }
    }

    pub fn set_ddc_config(
        &mut self,
        config: &maia_json::PutDDCConfig,
        input_samp_rate: f64,
    ) -> Result<()> {
        if let Err(e) = self.try_set_ddc_config(config, input_samp_rate) {
            if let Err(err) = self.try_set_ddc_config(&self.ddc_config, input_samp_rate) {
                tracing::error!("error reverting DDC configuration: {err}");
            }
            Err(e)
        } else {
            self.ddc_config.clone_from(config);
            Ok(())
        }
    }

    fn try_set_ddc_config(&self, config: &maia_json::PutDDCConfig, mut input_samp_rate: f64) -> Result<()> {
        self.try_set_ddc_frequency(config.frequency, input_samp_rate)
            .context("failed to configure DDC frequency")?;
        self.set_ddc_fir1(
            &config.fir1.coefficients,
            usize::try_from(config.fir1.decimation).unwrap(),
            input_samp_rate,
        )
        .context("failed to configure fir1")?;
        input_samp_rate /= config.fir1.decimation as f64;
        
        if let Some(config) = &config.fir2 {
            self.set_ddc_fir2(
                &config.coefficients,
                usize::try_from(config.decimation).unwrap(),
                input_samp_rate,
            )
            .context("failed to configure fir2")?;
            input_samp_rate /= config.decimation as f64;
        }
        
        if let Some(config) = &config.fir3 {
            self.set_ddc_fir3(
                &config.coefficients,
                usize::try_from(config.decimation).unwrap(),
                input_samp_rate,
            )
            .context("failed to configure fir3")?;
        }
        
        self.registers.ddc_control().modify(|_, w| {
            w.bypass2().bit(config.fir2.is_none()).bypass3().bit(config.fir3.is_none())
        });
        Ok(())
    }

    pub fn ddc_frequency(&self) -> f64 {
        self.ddc_config.frequency
    }

    pub fn set_ddc_frequency(&mut self, frequency: f64, input_samp_rate: f64) -> Result<()> {
        self.try_set_ddc_frequency(frequency, input_samp_rate)?;
        self.ddc_config.frequency = frequency;
        Ok(())
    }

    fn try_set_ddc_frequency(&self, frequency: f64, input_samp_rate: f64) -> Result<()> {
        if !(-0.5 * input_samp_rate..=0.5 * input_samp_rate).contains(&frequency) {
            anyhow::bail!("frequency {frequency} is out of range with input sample rate {input_samp_rate}");
        }
        let cycles_per_sample = frequency / input_samp_rate;
        const NCO_WIDTH: usize = 28;
        let scale = (1 << NCO_WIDTH) as f64;
        let nco_freq = (cycles_per_sample * scale).round() as i32;
        self.registers.ddc_frequency().modify(|_, w| unsafe { 
            w.frequency().bits(nco_freq as u32) 
        });
        Ok(())
    }

    impl_set_ddc_fir!(set_ddc_fir1, 0, true, decimation1, operations_minus_one1, odd_operations1);
    impl_set_ddc_fir!(set_ddc_fir2, 256, false, decimation2, operations_minus_one2, odd_operations1);
    impl_set_ddc_fir!(set_ddc_fir3, 512, true, decimation3, operations_minus_one3, odd_operations3);

    pub fn ddc_decimation(&self) -> usize {
        let mut decimation = usize::try_from(self.ddc_config.fir1.decimation).unwrap();
        if let Some(config) = &self.ddc_config.fir2 {
            decimation *= usize::try_from(config.decimation).unwrap();
        }
        if let Some(config) = &self.ddc_config.fir3 {
            decimation *= usize::try_from(config.decimation).unwrap();
        }
        decimation
    }

    // ---------- Recorder ----------
    pub fn recorder_input_frequency_offset(&self) -> f64 {
        self.spectrometer_input_frequency_offset()
    }

    pub fn recorder_input_decimation(&self) -> usize {
        self.spectrometer_input_decimation()
    }

    pub fn recorder_mode(&self) -> Result<maia_json::RecorderMode> {
        Ok(match self.registers.recorder_control().read().mode().bits() {
            0 => maia_json::RecorderMode::IQ16bit,
            1 => maia_json::RecorderMode::IQ12bit,
            2 => maia_json::RecorderMode::IQ8bit,
            _ => anyhow::bail!("invalid recorder mode value"),
        })
    }

    pub fn set_recorder_mode(&self, mode: maia_json::RecorderMode) {
        let mode = match mode {
            maia_json::RecorderMode::IQ16bit => 0,
            maia_json::RecorderMode::IQ12bit => 1,
            maia_json::RecorderMode::IQ8bit => 2,
        };
        self.registers.recorder_control().modify(|_, w| unsafe { 
            w.mode().bits(mode) 
        });
    }

    pub fn recorder_start(&self) {
        tracing::info!("starting recorder");
        self.registers.recorder_control().modify(|_, w| w.start().set_bit());
    }

    pub fn recorder_stop(&self) {
        tracing::info!("stopping recorder");
        self.registers.recorder_control().modify(|_, w| w.stop().set_bit());
    }

    pub fn recorder_next_address(&self) -> usize {
        usize::try_from(self.registers.recorder_next_address().read().bits()).unwrap()
    }
}

macro_rules! impl_interrupt_handler {
    ($($interrupt:ident),*) => {
        paste::paste! {
            fn new(uio: Uio, registers: Registers) -> InterruptHandler {
                InterruptHandler {
                    uio,
                    registers,
                    $(
                        [<notify_ $interrupt>]: Arc::new(Notify::new()),
                    )*
                }
            }

            async fn wait_and_notify(&mut self) -> Result<()> {
                self.uio.irq_enable().await?;
                self.uio.irq_wait().await?;
                let interrupts = self.registers.interrupts().read();
                $(
                    if interrupts.$interrupt().bit() {
                        self.[<notify_ $interrupt>].notify_one();
                    }
                )*;
                Ok(())
            }

            $(
                pub fn [<waiter_ $interrupt>](&self) -> InterruptWaiter {
                    InterruptWaiter { 
                        notify: Arc::clone(&self.[<notify_ $interrupt>]) 
                    }
                }
            )*
        }
    }
}

impl InterruptHandler {
    pub async fn run(mut self) -> Result<()> {
        loop { 
            self.wait_and_notify().await?; 
        }
    }

    impl_interrupt_handler!(spectrometer, recorder);
}

impl InterruptWaiter {
    pub fn wait(&self) -> impl std::future::Future<Output = ()> + '_ {
        self.notify.notified()
    }
}

impl Dma {
    async fn new(name: &str) -> anyhow::Result<Dma> {
        let buffer = RxBuffer::new(name)
            .await
            .with_context(|| format!("failed to open rxbuffer DMA buffer for {}", name))?;
        let num_buffers = buffer.num_buffers();
        if !num_buffers.is_power_of_two() {
            anyhow::bail!("num_buffers is not a power of 2");
        }
        Ok(Dma { 
            buffer, 
            last_written: None, 
            num_buffers_mask: num_buffers - 1 
        })
    }

    pub fn get_new_buffers<'a>(&'a mut self, last_written: usize) -> NewBuffers<'a> {
        let start = match self.last_written {
            Some(n) => (n + 1) & self.num_buffers_mask,
            None => (last_written + 1) & self.num_buffers_mask,
        };
        let end = (last_written + 1) & self.num_buffers_mask;
        self.last_written = Some(last_written);
        NewBuffers {
            base: self.buffer.base_ptr(),
            bufsize: self.buffer.buffer_size(),
            mask: self.num_buffers_mask,
            cur: start,
            end,
            first: true,
            rb: &self.buffer as *const RxBuffer,
            _pd: std::marker::PhantomData,
        }
    }
}

impl<'a> Iterator for NewBuffers<'a> {
    type Item = &'a [u8];
    fn next(&mut self) -> Option<Self::Item> {
        if self.cur == self.end && self.first {
            self.first = false;
            return None;
        }
        self.first = false;
        let n = self.cur;
        self.cur = (self.cur + 1) & self.mask;
        unsafe {
            let _ = (&*self.rb).cache_invalidate(n);
            let ptr = self.base.add(n * self.bufsize);
            Some(std::slice::from_raw_parts(ptr, self.bufsize))
        }
    }
}