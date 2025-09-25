//! Userspace driver for the rxbuffer device of the maia-sdr kernel module.
//!
//! This implements memory mapping and cache invalidation control, as provided
//! by the rxbuffer device implemented in `maia-sdr.ko`. The rxbuffer device
//! gives access to a DMA buffer formed by a ring of buffers of equal size. The
//! cache of each of the buffers in the ring can be invalidated independently.

use anyhow::{Context, Result};
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::Path;
use tokio::fs;

#[derive(Debug)]
pub struct RxBuffer {
    _file: fs::File,
    fd: RawFd,
    buffer: *mut libc::c_void,
    buffer_size: usize,
    num_buffers: usize,
}

unsafe impl Send for RxBuffer {}

impl RxBuffer {
    /// Opens an rxbuffer device.
    ///
    /// `name` is the filename under /dev (e.g. "maia-sdr-spectrometer").
    pub async fn new(name: &str) -> Result<RxBuffer> {
        // 1) open /dev
        let dev_path = format!("/dev/{name}");
        // tracing::debug!("rxbuffer: opening device {}", dev_path);
        let file = fs::File::open(&dev_path)
            .await
            .with_context(|| format!("open {}", dev_path))?;
        let fd = file.as_raw_fd();

        // 2) find sysfs base (try several layouts)
        let (bs_path, nb_path) = resolve_sysfs_paths(name)
            .with_context(|| format!("resolve sysfs for {}", name))?;
        // tracing::debug!("rxbuffer: using sysfs bs={}, nb={}", bs_path, nb_path);

        // 3) read sysfs
        let bs_str = fs::read_to_string(&bs_path)
            .await
            .with_context(|| format!("read {}", bs_path))?;
        let nb_str = fs::read_to_string(&nb_path)
            .await
            .with_context(|| format!("read {}", nb_path))?;

        let buffer_size = parse_hex_or_dec(bs_str.trim())
            .with_context(|| format!("parse buffer_size from {}", bs_path))?;
        let num_buffers = nb_str
            .trim()
            .parse::<usize>()
            .with_context(|| format!("parse num_buffers from {}", nb_path))?;

        // 4) mmap whole ring
        let map_len = buffer_size
            .checked_mul(num_buffers)
            .context("buffer_size * num_buffers overflow")?;
        let buffer = unsafe {
            match libc::mmap(
                std::ptr::null_mut::<libc::c_void>(),
                map_len,
                libc::PROT_READ,
                libc::MAP_SHARED,
                fd,
                0,
            ) {
                libc::MAP_FAILED => anyhow::bail!("mmap rxbuffer failed"),
                x => x,
            }
        };

        Ok(RxBuffer {
            _file: file,
            fd,
            buffer,
            buffer_size,
            num_buffers,
        })
    }
    #[inline]
    pub fn base_ptr(&self) -> *const u8 {
        self.buffer as *const u8
    }
    /// Returns the size in bytes of each of the buffers in the ring.
    pub fn buffer_size(&self) -> usize {
        self.buffer_size
    }

    /// Returns the number of buffers in the ring.
    pub fn num_buffers(&self) -> usize {
        self.num_buffers
    }

    /// Returns a slice that contains one of the buffers in the ring.
    ///
    /// # Panics
    ///
    /// This function panics if `num_buffer` is out of range.
    pub fn buffer_as_slice(&self, num_buffer: usize) -> &[u8] {
        assert!(num_buffer < self.num_buffers);
        unsafe {
            std::slice::from_raw_parts(
                self.buffer.add(num_buffer * self.buffer_size) as *const u8,
                self.buffer_size,
            )
        }
    }

    /// Invalidates CPU caches for one buffer in the ring.
    pub fn cache_invalidate(&self, num_buffer: usize) -> Result<()> {
        assert!(num_buffer < self.num_buffers);
        unsafe { ioctl::maia_kmod_cacheinv(self.fd, num_buffer as _) }?;
        Ok(())
    }
}

fn parse_hex_or_dec(s: &str) -> Result<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Ok(usize::from_str_radix(hex, 16)?)
    } else {
        Ok(t.parse::<usize>()?)
    }
}

fn resolve_sysfs_paths(name: &str) -> Result<(String, String)> {
    // Các khả năng phổ biến của layout sysfs:
    //  A. /sys/class/maia-sdr/<name>/{buffer_size,num_buffers}
    //  B. /sys/class/maia-sdr/<name>/device/{buffer_size,num_buffers}
    //  C. /sys/class/<name>/{buffer_size,num_buffers}                 (layout cũ)
    //  D. /sys/class/maia-sdr-<name>/{buffer_size,num_buffers}        (ít gặp)
    let bases = [
        format!("/sys/class/maia-sdr/{name}"),
        format!("/sys/class/maia-sdr/{name}/device"),
        format!("/sys/class/{name}"),
        format!("/sys/class/maia-sdr-{name}"),
    ];
    for base in bases {
        let bs = format!("{base}/buffer_size");
        let nb = format!("{base}/num_buffers");
        if Path::new(&bs).exists() && Path::new(&nb).exists() {
            return Ok((bs, nb));
        }
        tracing::debug!(
            "rxbuffer: sysfs base not usable: {} (bs={}, nb={})",
            base,
            Path::new(&bs).exists(),
            Path::new(&nb).exists()
        );
    }
    anyhow::bail!("no sysfs layout matched for {}", name);
}

mod ioctl {
    use nix::ioctl_write_int;

    const MAIA_SDR_IOC_MAGIC: u8 = b'M';
    const MAIA_SDR_CACHEINV: u8 = 0;

    ioctl_write_int!(maia_kmod_cacheinv, MAIA_SDR_IOC_MAGIC, MAIA_SDR_CACHEINV);
}

impl Drop for RxBuffer {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::munmap(
                self.buffer,
                self.buffer_size.saturating_mul(self.num_buffers),
            );
        }
    }
}
