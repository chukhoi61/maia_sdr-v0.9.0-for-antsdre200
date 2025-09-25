# maia_hdl/iqstream.py
# rtl/iqstream.py
#
# IQStream: ghi IQ interleaved (I16,Q16) vào vòng đệm DDR qua AXI4 write
# master.
# - Input ở domain 'sync', DMA/AXI ở domain 's_axi_lite' (CDC bằng
# AsyncFIFO).
# - Pack 1 mẫu thành 32-bit: [31:16] = I, [15:0] = Q.
# - REMOVED: Auto-gating logic for debugging

from amaranth import *
from amaranth.lib.fifo import AsyncFIFO
from amaranth.lib.cdc import DomainRenamer

class AXIWriteMaster(Elaboratable):
    """AXI4 write-only master (burst INCR)."""
    
    def __init__(self, addr_width=32, data_width=32):
        assert data_width % 8 == 0
        self.addr_width = addr_width
        self.data_width = data_width
        
        # --- AXI AW channel ---
        self.aw_addr = Signal(addr_width)
        self.aw_valid = Signal()
        self.aw_ready = Signal()
        self.aw_len = Signal(8)  # beats-1
        self.aw_size = Signal(3)  # bytes/beat = 2^AWSIZE
        self.aw_burst = Signal(2)  # 01b = INCR
        
        # --- AXI W channel ---
        self.w_data = Signal(data_width)
        self.w_strb = Signal(data_width // 8, reset=(1 << (data_width // 8)) - 1)
        self.w_last = Signal()
        self.w_valid = Signal()
        self.w_ready = Signal()
        
        # --- AXI B channel ---
        self.b_valid = Signal()  # INPUT từ slave
        self.b_ready = Signal(reset=1)  # luôn sẵn sàng nhận phản hồi
        
        # --- Lệnh burst ---
        self.cmd_addr = Signal(addr_width)
        self.cmd_len = Signal(8)  # beats-1
        self.cmd_valid = Signal()
        self.cmd_ready = Signal()
        
        # --- Stream dữ liệu vào ---
        self.s_data = Signal(data_width)
        self.s_last = Signal()
        self.s_valid = Signal()
        self.s_ready = Signal()

    def ports(self):
        return [
            # AW
            self.aw_addr, self.aw_valid, self.aw_ready,
            self.aw_len, self.aw_size, self.aw_burst,
            # W
            self.w_data, self.w_strb, self.w_last, self.w_valid,
            self.w_ready,
            # B
            self.b_valid, self.b_ready,
        ]

    def elaborate(self, platform):
        m = Module()
        
        sending = Signal(reset=0)
        
        m.d.comb += [
            self.aw_size.eq(2),  # 32-bit data => 4 B/beat
            self.aw_burst.eq(0b01),  # INCR
            self.s_ready.eq(self.w_ready & sending),
            self.b_ready.eq(1),
        ]
        
        # Phát AW khi rảnh & có lệnh
        with m.If(~sending & self.cmd_valid):
            m.d.sync += [
                self.aw_addr.eq(self.cmd_addr),
                self.aw_len.eq(self.cmd_len),
                self.aw_valid.eq(1),
            ]
            m.d.comb += self.cmd_ready.eq(1)
        
        # Handshake AW -> bắt đầu burst
        aw_fire = Signal()
        m.d.comb += aw_fire.eq(self.aw_valid & self.aw_ready)
        with m.If(aw_fire):
            m.d.sync += [
                self.aw_valid.eq(0),
                sending.eq(1),
            ]
        
        # Kênh W
        with m.If(sending):
            with m.If(self.s_valid & self.w_ready):
                m.d.sync += [
                    self.w_data.eq(self.s_data),
                    self.w_valid.eq(1),
                    self.w_last.eq(self.s_last),
                ]
                with m.If(self.s_last):
                    m.d.sync += sending.eq(0)
            with m.Else():
                m.d.sync += [
                    self.w_valid.eq(0),
                    self.w_last.eq(0),
                ]
        with m.Else():
            m.d.sync += [
                self.w_valid.eq(0),
                self.w_last.eq(0),
            ]
        
        return m


class IQStream(Elaboratable):
    """Writer vòng đệm DDR cho IQ interleaved I16/Q16 (32-bit/beat).
    
    - Input (strobe_in/re_in/im_in) ở domain 'sync'.
    - AXI write master ở domain 's_axi_lite'.
    - last_buffer tăng mỗi khi ghi xong 1 buffer.
    - REMOVED: Auto-gating logic for debugging
    """
    
    def __init__(self, base_addr, num_buf_bits,
                 dma_name="m_axi_iqstream",
                 buf_bytes=256*1024, width_in=16):
        assert buf_bytes % 4 == 0, "BUF_BYTES phải bội số 4 (1 mẫu IQ = 4 bytes)"
        
        self.base_addr = base_addr
        self.num_buf_bits = num_buf_bits
        self.num_bufs = 1 << num_buf_bits
        self.buf_bytes = buf_bytes
        self.width_in = width_in
        
        # input (sync)
        self.strobe_in = Signal()
        self.re_in = Signal(width_in)
        self.im_in = Signal(width_in)
        self.enable = Signal(reset=0)
        
        # REMOVED: Auto-gating inputs (still here for compatibility but unused)
        self.source_ddc = Signal()  # 0=AD9361, 1=DDC
        self.ddc_enabled = Signal()  # DDC core enable status
        
        # status (s_axi_lite)
        self.last_buffer = Signal(num_buf_bits)
        
        # AXI write master
        self.dma = type("DMA", (), {})()
        self.dma.axi = AXIWriteMaster(addr_width=32, data_width=32)

    def ports(self):
        return self.dma.axi.ports() + [
            self.strobe_in, self.re_in, self.im_in, self.enable,
            self.last_buffer,
            self.source_ddc, self.ddc_enabled  # Keep for compatibility
        ]

    def elaborate(self, platform):
        m = Module()
        
        # AXI master chạy ở domain 's_axi_lite'
        m.submodules.axi = axi = DomainRenamer({'sync': 's_axi_lite'})(self.dma.axi)
        
        # FIFO CDC: write ở 'sync', read ở 's_axi_lite'
        m.submodules.fifo = fifo = AsyncFIFO(width=32, depth=4096,
                                            w_domain='sync',
                                            r_domain='s_axi_lite')
        
        # ----------------------------
        # WRITE SIDE (sync): pack IQ WITHOUT auto-gating
        # ----------------------------
        sample32 = Cat(self.im_in.as_unsigned(),
                      self.re_in.as_unsigned())  # [31:16]=I, [15:0]=Q
        
        # SIMPLIFIED: No auto-gating, just check basic conditions
        write_enable = Signal()
        m.d.comb += write_enable.eq(
            self.enable & self.strobe_in & fifo.w_rdy
            # REMOVED: & data_valid
        )
        
        with m.If(write_enable):
            m.d.comb += [
                fifo.w_en.eq(1),
                fifo.w_data.eq(sample32),
            ]
        
        # ------------------------------------
        # DMA / READ SIDE (s_axi_lite domain)
        # ------------------------------------
        
        # Giảm burst để fair với ETH/ADC/DAC
        BURST_BEATS = 8  # 8 * 4B = 32B / burst
        BYTES_PER_BEAT = 4
        
        byte_cnt = Signal(range(self.buf_bytes))  # byte đã ghi trong buffer hiện tại
        buf_idx = Signal(self.num_buf_bits)  # index buffer hiện tại
        addr_curr = Signal(32, reset=self.base_addr)  # địa chỉ ghi hiện tại
        sending = Signal(reset=0)
        beats_cnt = Signal(range(BURST_BEATS))
        
        # Tính số beat cho burst hiện tại (cắt nếu sắp hết buffer)
        remain_bytes = Signal(range(self.buf_bytes + 1))
        beats_this_burst = Signal(range(BURST_BEATS + 1))
        m.d.comb += remain_bytes.eq(self.buf_bytes - byte_cnt)
        
        with m.If(remain_bytes < BURST_BEATS * BYTES_PER_BEAT):
            m.d.comb += beats_this_burst.eq(remain_bytes // BYTES_PER_BEAT)
        with m.Else():
            m.d.comb += beats_this_burst.eq(BURST_BEATS)
        
        # Điều kiện bắt đầu burst
        can_start = Signal()
        m.d.comb += can_start.eq(self.enable & ~sending & fifo.r_rdy & (beats_this_burst > 0))
        
        # Phát AW
        with m.If(can_start):
            m.d.comb += [
                axi.cmd_addr.eq(addr_curr),
                axi.cmd_len.eq(beats_this_burst - 1),  # AWLEN = beats-1
                axi.cmd_valid.eq(1),
            ]
        
        # Handshake AW
        aw_fire = Signal()
        m.d.comb += aw_fire.eq(axi.aw_valid & axi.aw_ready)
        with m.If(aw_fire):
            m.d.s_axi_lite += [
                sending.eq(1),
                beats_cnt.eq(0),
            ]
        
        # Luồng dữ liệu r -> AXI W
        m.d.comb += [
            axi.s_valid.eq(fifo.r_rdy & sending),
            axi.s_data.eq(fifo.r_data),
            axi.s_last.eq(beats_cnt == (beats_this_burst - 1)),
            fifo.r_en.eq(axi.w_ready & fifo.r_rdy & sending),
        ]
        
        with m.If(sending & axi.w_ready & fifo.r_rdy):
            m.d.s_axi_lite += [
                beats_cnt.eq(Mux(beats_cnt == (beats_this_burst - 1), 0, beats_cnt + 1)),
                byte_cnt.eq(byte_cnt + BYTES_PER_BEAT),
                addr_curr.eq(addr_curr + BYTES_PER_BEAT),
            ]
            
            with m.If(beats_cnt == (beats_this_burst - 1)):
                m.d.s_axi_lite += sending.eq(0)
        
        # Hoàn tất 1 buffer → quay vòng chỉ số & base address
        with m.If(byte_cnt >= (self.buf_bytes - BYTES_PER_BEAT)):
            m.d.s_axi_lite += [
                byte_cnt.eq(0),
                buf_idx.eq(Mux(buf_idx == (self.num_bufs - 1), 0, buf_idx + 1)),
                self.last_buffer.eq(Mux(buf_idx == (self.num_bufs - 1), 
                                       0, buf_idx + 1)),
                addr_curr.eq(Mux(buf_idx == (self.num_bufs - 1),
                                self.base_addr,
                                self.base_addr + (buf_idx + 1) * self.buf_bytes)),
            ]
        
        # Reset logic khi tắt enable (DMA side)
        with m.If(~self.enable):
            m.d.s_axi_lite += [
                byte_cnt.eq(0),
                buf_idx.eq(0),
                self.last_buffer.eq(0),
                addr_curr.eq(self.base_addr),
                sending.eq(0),
                beats_cnt.eq(0),
            ]
        
        return m
