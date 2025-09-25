#
# Copyright (C) 2024 Daniel Estevez <daniel@destevez.net>
#
# This file is part of maia-sdr
#
# SPDX-License-Identifier: MIT
#

from amaranth import *
from amaranth.lib.fifo import SyncFIFO


class IQTap(Elaboratable):
    """IQ Tap Component
    
    Taps IQ data stream để UDP streaming mà không ảnh hưởng main dataflow.
    Insert giữa rxiq_cdc output và spectrometer input.
    """
    
    def __init__(self, width=16, fifo_depth=4096):
        self.width = width
        self.fifo_depth = fifo_depth
        
        # Input IQ stream (từ rxiq_cdc)
        self.re_in = Signal(width)
        self.im_in = Signal(width)
        self.strobe_in = Signal()
        
        # Pass-through output (tới spectrometer - unchanged dataflow)
        self.re_out = Signal(width)
        self.im_out = Signal(width) 
        self.strobe_out = Signal()
        
        # Control signals
        self.enable = Signal()
        self.decimation = Signal(16, reset=10)
        self.reset_overflow = Signal()
        
        # Status signals
        self.fifo_level = Signal(16)
        self.overflow = Signal()
        
        # Tap output interface
        self.tap_re_out = Signal(width)
        self.tap_im_out = Signal(width)
        self.tap_valid = Signal()
        self.tap_ready = Signal()
        
    def elaborate(self, platform):
        m = Module()
        
        # Pass-through connection (main dataflow không thay đổi)
        m.d.sync += [
            self.re_out.eq(self.re_in),
            self.im_out.eq(self.im_in),
            self.strobe_out.eq(self.strobe_in),
        ]
        
        # Decimation counter
        decimation_counter = Signal(16)
        
        # FIFO để buffer tapped samples
        # Store combined I+Q as 32-bit words
        fifo = SyncFIFO(width=32, depth=self.fifo_depth)
        m.submodules.fifo = fifo
        
        # Input processing: Tap và decimate
        tap_sample = Signal()
        m.d.comb += tap_sample.eq(self.enable & self.strobe_in)
        
        with m.If(tap_sample):
            with m.If(decimation_counter == 0):
                # Combine I,Q into 32-bit word
                combined_sample = Signal(32)
                m.d.comb += combined_sample.eq(Cat(self.re_in, self.im_in))
                
                # Write to FIFO if space available
                with m.If(fifo.w_rdy):
                    m.d.comb += [
                        fifo.w_data.eq(combined_sample),
                        fifo.w_en.eq(1),
                    ]
                    m.d.sync += decimation_counter.eq(self.decimation)
                with m.Else():
                    # FIFO full - set overflow
                    m.d.sync += self.overflow.eq(1)
                    m.d.sync += decimation_counter.eq(self.decimation)
            with m.Else():
                m.d.sync += decimation_counter.eq(decimation_counter - 1)
        
        # Output processing: Read from FIFO
        m.d.comb += [
            self.tap_valid.eq(fifo.r_rdy),
            fifo.r_en.eq(self.tap_valid & self.tap_ready),
            self.tap_re_out.eq(fifo.r_data[:16]),
            self.tap_im_out.eq(fifo.r_data[16:32]),
        ]
        
        # Status
        m.d.comb += self.fifo_level.eq(fifo.r_level)
        
        # Reset overflow when requested
        with m.If(self.reset_overflow):
            m.d.sync += self.overflow.eq(0)
        
        return m
