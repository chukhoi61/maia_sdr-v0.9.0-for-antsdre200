//! maia-httpd application.
//!
//! This module contains a top-level structure [`App`] that represents the whole
//! maia-httpd application and a structure [`AppState`] that contains the
//! application state.

use crate::{
    args::Args,
    fpga::{InterruptHandler, IpCore},
    httpd::{self, RecorderFinishWaiter, RecorderState},
    iio::Ad9361,
    iq_udp_stream::IQUdpStreamer,  // FIXED: Import IQUdpStreamer
    spectrometer::{Spectrometer, SpectrometerConfig},
};
use anyhow::Result;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

/// maia-httpd application.
///
/// This struct represents the maia-sdr application. It owns the different
/// objects of which the application is formed, and runs them concurrently.
#[derive(Debug)]
pub struct App {
    httpd: httpd::Server,
    interrupt_handler: InterruptHandler,
    recorder_finish: RecorderFinishWaiter,
    spectrometer: Spectrometer,
    iq_udp_streamer: Option<JoinHandle<Result<()>>>,  // FIXED: Optional UDP streamer handle
}

impl App {
    /// Creates a new application.
    #[tracing::instrument(name = "App::new", level = "debug")]
    pub async fn new(args: &Args) -> Result<App> {
        // Initialize and build application state
        let (ip_core, interrupt_handler) = IpCore::take().await?;
        let ip_core = std::sync::Mutex::new(ip_core);
        let ad9361 = tokio::sync::Mutex::new(Ad9361::new().await?);
        let recorder = RecorderState::new(&ad9361, &ip_core).await?;
        
        let state = AppState(Arc::new(State {
            ad9361,
            ip_core,
            recorder,
            spectrometer_config: Default::default(),
        }));
        
        // Initialize spectrometer sample rate and mode
        state.spectrometer_config().set_samp_rate_mode(
            state.ad9361().lock().await.get_sampling_frequency().await? as f32,
            state.ip_core().lock().unwrap().spectrometer_mode(),
        );

        // Build application objects

        let (waterfall_sender, _) = broadcast::channel(16);
        let spectrometer = Spectrometer::new(
            state.clone(),
            interrupt_handler.waiter_spectrometer(),
            waterfall_sender.clone(),
        );

        let recorder_finish =
            RecorderFinishWaiter::new(state.clone(), interrupt_handler.waiter_recorder());

        let httpd = httpd::Server::new(&args.listen, state.clone(), waterfall_sender).await?;

        // FIXED: Initialize IQ UDP streamer conditionally
        let iq_udp_streamer = if std::env::var("MAIA_IQ_UDP_DISABLE").is_ok() {
            tracing::info!("IQ UDP streaming disabled by MAIA_IQ_UDP_DISABLE env var");
            None
        } else {
            match IQUdpStreamer::new(state.clone()).await {
                Ok(streamer) => {
                    match streamer.spawn().await {
                        Ok(handle) => {
                            tracing::info!("IQ UDP streamer started successfully");
                            Some(handle)
                        }
                        Err(e) => {
                            tracing::warn!("Failed to spawn IQ UDP streamer: {}", e);
                            None
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!("Failed to initialize IQ UDP streamer: {}", e);
                    None
                }
            }
        };

        Ok(App {
            httpd,
            interrupt_handler,
            recorder_finish,
            spectrometer,
            iq_udp_streamer,  // FIXED: Store the handle
        })
    }

    /// Runs the application.
    ///
    /// This only returns if one of the objects that form the application fails.
    #[tracing::instrument(name = "App::run", level = "debug", skip_all)]
    pub async fn run(self) -> Result<()> {
        // FIXED: Include IQ UDP streamer in the select if available
        match self.iq_udp_streamer {
            Some(iq_handle) => {
                tokio::select! {
                    ret = self.httpd.run() => {
                        tracing::info!("HTTP server finished: {:?}", ret);
                        ret
                    },
                    ret = self.interrupt_handler.run() => {
                        tracing::info!("Interrupt handler finished: {:?}", ret);
                        ret
                    },
                    ret = self.recorder_finish.run() => {
                        tracing::info!("Recorder finish waiter finished: {:?}", ret);
                        ret
                    },
                    ret = self.spectrometer.run() => {
                        tracing::info!("Spectrometer finished: {:?}", ret);
                        ret
                    },
                    ret = iq_handle => {
                        match ret {
                            Ok(Ok(())) => {
                                tracing::info!("IQ UDP streamer completed successfully");
                                Ok(())
                            }
                            Ok(Err(e)) => {
                                tracing::error!("IQ UDP streamer failed: {}", e);
                                Err(e)
                            }
                            Err(e) => {
                                tracing::error!("IQ UDP streamer task panicked: {}", e);
                                anyhow::bail!("IQ UDP streamer task panicked: {}", e)
                            }
                        }
                    }
                }
            }
            None => {
                // Run without IQ UDP streamer
                tokio::select! {
                    ret = self.httpd.run() => {
                        tracing::info!("HTTP server finished: {:?}", ret);
                        ret
                    },
                    ret = self.interrupt_handler.run() => {
                        tracing::info!("Interrupt handler finished: {:?}", ret);
                        ret
                    },
                    ret = self.recorder_finish.run() => {
                        tracing::info!("Recorder finish waiter finished: {:?}", ret);
                        ret
                    },
                    ret = self.spectrometer.run() => {
                        tracing::info!("Spectrometer finished: {:?}", ret);
                        ret
                    },
                }
            }
        }
    }
}

/// Application state.
///
/// This struct contains the application state that needs to be shared between
/// different modules, such as different Axum handlers in the HTTP server. The
/// struct behaves as an `Arc<...>`. It is cheaply clonable and clones represent
/// a reference to a shared object.
#[derive(Debug, Clone)]
pub struct AppState(Arc<State>);

#[derive(Debug)]
struct State {
    ad9361: tokio::sync::Mutex<Ad9361>,
    ip_core: Mutex<IpCore>,
    recorder: RecorderState,
    spectrometer_config: SpectrometerConfig,
}

impl AppState {
    /// Gives access to the [`Ad9361`] object of the application.
    pub fn ad9361(&self) -> &tokio::sync::Mutex<Ad9361> {
        &self.0.ad9361
    }

    /// Gives access to the [`IpCore`] object of the application.
    pub fn ip_core(&self) -> &Mutex<IpCore> {
        &self.0.ip_core
    }

    /// Gives access to the [`RecorderState`] object of the application.
    pub fn recorder(&self) -> &RecorderState {
        &self.0.recorder
    }

    /// Gives access to the [`SpectrometerConfig`] object of the application.
    pub fn spectrometer_config(&self) -> &SpectrometerConfig {
        &self.0.spectrometer_config
    }

    /// Returns the AD9361 sampling frequency.
    pub async fn ad9361_samp_rate(&self) -> Result<f64> {
        Ok(self.ad9361().lock().await.get_sampling_frequency().await? as f64)
    }
}