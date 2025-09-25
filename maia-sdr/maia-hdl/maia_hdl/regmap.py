# --- Cuối file register.py (hoặc đưa vào file mới regmap.py) ---

from .register import (
    Register, Registers, RegisterMap,
    Field, Access,
)

# 1) Khai báo bank "control" tại offset 0x0000 với một register duy nhất
control_bank = Registers(
    name="control",
    registers={
        # địa chỉ 0x00 trong bank này
        0x00: Register(
            name="fft_control",
            fields=[
                # Cho phép đọc/ghi fft_size (32-bit), khởi reset ở 4096
                Field("fft_size", Access.RW, width=32, reset=4096),
            ],
            width=32,
            interrupt=False,
        ),
    },
    address_width=4,  # vừa đủ đánh địa chỉ 0x0–0xF trong bank
    width=32,
)

# 2) Tạo map tổng
maia_regmap = RegisterMap(
    registers={ 
        # base-address 0x0000 → control_bank
        0x0000: control_bank,
    },
    metadata={
        "vendor":      "maia-sdr",
        "vendorID":    "0x0000",
        "name":        "MaiaSDRCore",
        "series":      "maia-series",
        "version":     "0.9.0",
        "description": "Maia SDR control registers",
        "licenseText":"MIT",
    }
)

