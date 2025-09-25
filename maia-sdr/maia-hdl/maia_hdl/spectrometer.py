# spectrometer.py
#
# Copyright (C) 2022-2024 Daniel Estevez <daniel@destevez.net>
#
# This file is part of maia-sdr
#
# SPDX-License-Identifier: MIT
#

from amaranth import *
import amaranth.back.verilog
import numpy as np

from .dma import DmaBRAMWrite
from .fft import FFT
from .spectrum_integrator import SpectrumIntegrator
from .regmap import control_bank  # <-- import CSR bank

class Spectrometer(Elaboratable):
    """Spectrometer

    This elaboratable uses an FFT and a spectrum integrator to compute
    waterfall data. The data is written to an AXI bus using a DMA
    (DMABramWrite). It also exposes một CSR bank để CPU có thể điều khiển
    các thông số runtime (vd. fft_size).
    """
    def __init__(self, dma_base_address, dma_buffers_log2, dma_name=None,
                 domain_2x='clk2x', domain_3x='clk3x'):
        self._domain_2x = domain_2x
        self._domain_3x = domain_3x
        self.fft_order_log2 = 12
        self.width_in = 16

        self.nint_width = 10

        self.dma = DmaBRAMWrite(
            dma_base_address, dma_buffers_log2,
            self.fft_order_log2, name=dma_name)

        # streaming IQ inputs
        self.strobe_in = Signal()
        self.common_edge_2x = Signal()
        self.common_edge_3x = Signal()
        self.re_in = Signal(signed(self.width_in))
        self.im_in = Signal(signed(self.width_in))

        # control signals for integrator
        self.number_integrations = Signal(self.nint_width)
        self.abort = Signal()
        self.peak_detect = Signal()
        # outputs
        self.last_buffer = Signal(dma_buffers_log2)
        self.interrupt_out = Signal()

        # --- CSR interface signals ---
        # đọc/ghi từ CPU
        self.csr_ren     = Signal()
        self.csr_wstrobe = Signal(control_bank.nstrobes)
        self.csr_addr    = Signal(control_bank.aw)
        self.csr_wdata   = Signal(control_bank.w)
        # trả về kết quả đọc/ghi
        self.csr_rdata   = Signal(control_bank.w)
        self.csr_rdone   = Signal()
        self.csr_wdone   = Signal()

    def ports(self):
        # expose all ports so khi convert Verilog hoặc connect với bus ở top-level bạn có sẵn
        return self.dma.axi.ports() + [
            # IQ path
            self.strobe_in,
            self.common_edge_2x,
            self.common_edge_3x,
            self.re_in,
            self.im_in,
            self.number_integrations,
            self.abort,
            self.last_buffer,
            self.interrupt_out,
            # CSR bus
            self.csr_ren,
            self.csr_wstrobe,
            self.csr_addr,
            self.csr_wdata,
            self.csr_rdata,
            self.csr_rdone,
            self.csr_wdone,
        ]

    def elaborate(self, platform):
        m = Module()

        # --- instantiate CSR bank và nối vào signals ---
        m.submodules.csr = control_bank
        m.d.comb += [
            control_bank.ren.eq(self.csr_ren),
            control_bank.wstrobe.eq(self.csr_wstrobe),
            control_bank.address.eq(self.csr_addr),
            control_bank.wdata.eq(self.csr_wdata),
            self.csr_rdata.eq(control_bank.rdata),
            self.csr_rdone.eq(control_bank.rdone),
            self.csr_wdone.eq(control_bank.wdone),
        ]

        # FFT + integrator + DMA như cũ
        truncates = [[0, 1]] * (self.fft_order_log2 // 2)
        m.submodules.fft = fft = FFT(
            self.width_in, self.fft_order_log2, 'R22',
            width_twiddle=16, truncates=truncates,
            use_bram_reg=True, window='blackmanharris',
            cmult3x=True,
            domain_2x=self._domain_2x, domain_3x=self._domain_3x)
        width_fft_out = len(fft.re_out)
        assert width_fft_out == 22

        spectrum_fp_width = 18
        m.submodules.integrator = integrator = SpectrumIntegrator(
            self._domain_3x, width_fft_out, spectrum_fp_width,
            self.nint_width, self.fft_order_log2)
        # Form 64-bit rdata cho DMA
        dma_rdata = Cat(
            integrator.rdata_value,
            Const(0, 64 - 8 - len(integrator.rdata_value)),
            integrator.rdata_exponent,
            Const(0, 8 - len(integrator.rdata_exponent))
        )
        assert len(integrator.rdata_value) == 47
        assert len(integrator.rdata_exponent) == 3
        assert len(dma_rdata) == 64

        m.submodules.dma = dma = self.dma

        # lưu trạng thái busy trước khi update (dùng cho interrupt)
        dma_busy_q = Signal()
        m.d.sync += dma_busy_q.eq(dma.busy)

        m.d.comb += [
            # feed inputs vào FFT
            fft.clken.eq(self.strobe_in),
            fft.common_edge_2x.eq(self.common_edge_2x),
            fft.common_edge_3x.eq(self.common_edge_3x),
            fft.re_in.eq(self.re_in),
            fft.im_in.eq(self.im_in),

            # integrator
            integrator.nint.eq(self.number_integrations),
            integrator.abort.eq(self.abort),
            integrator.peak_detect.eq(self.peak_detect),
            integrator.clken.eq(self.strobe_in),
            integrator.common_edge.eq(self.common_edge_3x),
            integrator.input_last.eq(fft.out_last),
            integrator.re_in.eq(fft.re_out),
            integrator.im_in.eq(fft.im_out),
            integrator.rdaddr.eq(dma.raddr),
            integrator.rden.eq(dma.ren),

            # DMA
            dma.rdata.eq(dma_rdata),
            dma.start.eq(integrator.done),
            self.last_buffer.eq(dma.last_buffer),

            # interrupt khi DMA chuyển xong buffer
            self.interrupt_out.eq(~dma.busy & dma_busy_q),
        ]
        return m


if __name__ == '__main__':
    spectrometer = Spectrometer(0x1000_0000, 5)
    amaranth.cli.main(
        spectrometer, ports=spectrometer.ports())

