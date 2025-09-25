//! UDP IQ streamer (no header).
//! Đọc DMA ring /dev/maia-sdr-iqstream theo thời gian thực và phát IQ (i16 xen kẽ) qua UDP.
//! SIMPLIFIED: Không còn điều khiển IQStream, để fpga.rs init handle.

use anyhow::{Context, Result};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;
use crate::app::AppState;
use crate::rxbuffer::RxBuffer;
use tracing::{debug, error, info, warn};

/// Default UDP destination (broadcast).
const DEFAULT_UDP_ADDR: &str = "192.168.1.255:2509";

/// Max payload per datagram để tránh fragmentation.
/// Phải là bội số 4 (mỗi mẫu IQ = 4 byte: i16 I + i16 Q).
const MAX_DATAGRAM: usize = 1400;
const CHUNK_BYTES: usize = MAX_DATAGRAM - (MAX_DATAGRAM % 4);

/// Background task wrapper.
#[derive(Debug)]
pub struct IQUdpStreamer {
    state: AppState,
    dest: SocketAddr,
}

impl IQUdpStreamer {
    pub async fn new(state: AppState) -> Result<Self> {
        // Đích UDP từ env hoặc mặc định (broadcast)
        let dest: SocketAddr = std::env::var("MAIA_IQ_UDP_ADDR")
            .unwrap_or_else(|_| DEFAULT_UDP_ADDR.to_string())
            .parse()
            .context("invalid MAIA_IQ_UDP_ADDR")?;

        info!("IQ UDP: will stream to {}", dest);
        
        // === SIMPLIFIED: BỎ IQStream control ===
        // IQStream đã được init trong fpga::IpCore::take()
        // RTL sẽ tự gate theo DDC enable status
        
        // Log trạng thái hiện tại để debug
        {
            let ip = state.ip_core().lock().unwrap();
            let (en, dsrc, lb) = ip.iqstream_status();
            let cnt = ip.iqstream_strobe_count();
            info!("IQ UDP init check: enable={}, use_ddc_out={}, last_buffer={}, strobe_count={}",
                  en, dsrc, lb, cnt);
        }

        Ok(Self { state, dest })
    }

    /// Spawn background task. Returns a JoinHandle that can be awaited by App::run.
    pub async fn spawn(self) -> Result<JoinHandle<Result<()>>> {
        let mut ring = IqRing::new("maia-sdr-iqstream").await?;
        let (nb, bs) = ring.info();
        info!("IQ UDP: ring ready: num_buffers={}, buf_size={}", nb, bs);

        let dest = self.dest;
        let state = self.state.clone();
        let sock = Arc::new(
            UdpSocket::bind(("0.0.0.0", 0))
                .await
                .context("bind UDP socket failed")?,
        );
        sock.set_broadcast(true).context("set_broadcast failed")?;
        if let Ok(local) = sock.local_addr() {
            info!("IQ UDP: socket bound on {}, dest={}", local, dest);
        }

        let task_sock = sock.clone();
        let handle = tokio::spawn(async move {
            let mut last_written: Option<usize> = None;
            let mut prev_hw_last: Option<usize> = None;
            let mut prev_cnt: u32 = 0;
            let mut idle_loops: u64 = 0;

            loop {
                // === SIMPLIFIED: BỎ set enable ===
                // IQStream control được handle ở fpga.rs level

                // Đọc chỉ số buffer cuối do HW vừa ghi
                let (num_buffers, _buf_size) = ring.info();
                let (hw_last, cnt_now) = {
                    let ip = state.ip_core().lock().unwrap();
                    (ip.iqstream_last_buffer(), ip.iqstream_strobe_count())
                };

                // Theo dõi tiến độ DMA
                match prev_hw_last {
                    None => {
                        info!("IQ UDP: initial hw_last = {}, strobe_count={}", hw_last, cnt_now);
                        prev_hw_last = Some(hw_last);
                        prev_cnt = cnt_now;
                        idle_loops = 0;
                    }
                    Some(prev) if prev != hw_last || cnt_now != prev_cnt => {
                        debug!(
                            "IQ UDP: hw_last {} -> {}, strobe_count {} -> {}",
                            prev, hw_last, prev_cnt, cnt_now
                        );
                        prev_hw_last = Some(hw_last);
                        prev_cnt = cnt_now;
                        idle_loops = 0;
                    }
                    Some(_) => {
                        idle_loops += 1;
                        
                        if idle_loops % 1000 == 0 {
                            // Detailed debug khi idle quá lâu
                            let (en, dsrc, lb_now, cnt_readback, ddc_enabled) = {
                                let ip = state.ip_core().lock().unwrap();
                                let (en, dsrc, lb) = ip.iqstream_status();
                                let ddc_enabled = ip.ddc_config_summary(61.44e6).enabled; // Assume 61.44MHz
                                (en, dsrc, lb, ip.iqstream_strobe_count(), ddc_enabled)
                            };
                            warn!(
                                "IQ UDP: hw_last not moving (={}); readback -> enable={}, use_ddc_out={}, lb={}, strobe_count={}, ddc_enabled={}; num_buffers={}",
                                hw_last, en, dsrc, lb_now, cnt_readback, ddc_enabled, num_buffers
                            );
                        }
                    }
                }

                // Duyệt các buffer mới giữa (last_written, hw_last]
                let mut any = false;
                let mut iter = new_buffers_iter(hw_last, last_written, num_buffers);
                while let Some(idx) = iter.next() {
                    any = true;
                    if let Err(e) = ring.cache_invalidate(idx) {
                        error!("IQ UDP: cache_invalidate({}) error: {}", idx, e);
                        break;
                    }

                    let data = ring.buffer_slice(idx);
                    // Gửi UDP theo từng mảng MTU-safe (bội số 4 bytes)
                    let mut offset = 0usize;
                    while offset < data.len() {
                        let end = (offset + CHUNK_BYTES).min(data.len());
                        let chunk = &data[offset..end];
                        if let Err(e) = task_sock.send_to(chunk, dest).await {
                            error!("IQ UDP: send_to error: {}", e);
                            break;
                        }
                        offset = end;
                    }
                }

                // Cập nhật mốc đã xử lý
                last_written = Some(hw_last);

                // Nhường CPU
                if !any {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                } else {
                    tokio::task::yield_now().await;
                }
            }
        });

        Ok(handle)
    }
}

/// Iterate ring indices between (last_written, hw_last] on a power-of-two ring.
fn new_buffers_iter(
    hw_last: usize,
    last_written: Option<usize>,
    num_buffers: usize,
) -> impl Iterator<Item = usize> {
    let start = match last_written {
        Some(n) => n + 1,
        None => hw_last + 1,
    };
    let mask = num_buffers - 1;
    (start..)
        .map(move |n| n & mask)
        .take_while(move |&n| n != ((hw_last + 1) & mask))
}

#[derive(Debug)]
struct IqRing {
    rx: RxBuffer,
    num_buffers: usize,
    buf_size: usize,
}

impl IqRing {
    async fn new(dev_name: &str) -> Result<Self> {
        let rx = RxBuffer::new(dev_name)
            .await
            .with_context(|| format!("open RxBuffer '{}'", dev_name))?;
        let num_buffers = rx.num_buffers();
        let buf_size = rx.buffer_size();
        if !num_buffers.is_power_of_two() {
            anyhow::bail!("num_buffers must be a power of two");
        }
        Ok(Self { rx, num_buffers, buf_size })
    }

    fn info(&self) -> (usize, usize) {
        (self.num_buffers, self.buf_size)
    }

    fn cache_invalidate(&mut self, index: usize) -> Result<()> {
        self.rx.cache_invalidate(index)
    }

    fn buffer_slice(&self, index: usize) -> &[u8] {
        self.rx.buffer_as_slice(index)
    }
}