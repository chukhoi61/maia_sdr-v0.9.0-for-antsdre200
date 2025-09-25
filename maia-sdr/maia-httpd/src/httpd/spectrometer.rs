// src/httpd/spectrometer.rs

use super::json_error::JsonError;
use crate::app::AppState;
use anyhow::Result;
use axum::{extract::State, Json};
use maia_json::{PatchSpectrometer, Spectrometer};

/// Vì trong HDL trường `number_integrations` được khai báo 10 bit,
/// nên giá trị hợp lệ nằm trong [1, 2^10−1]
const MAX_INTEGRATIONS: u32 = (1 << 10) - 1;

/// Lấy trạng thái spectrometer dưới dạng JSON
pub async fn spectrometer_json(state: &AppState) -> Result<Spectrometer> {
    // Lấy sample rate từ AD9361
    let ad9361_samp_rate = state.ad9361_samp_rate().await?;
    // Khóa ip_core để đọc các thông số
    let ip = state.ip_core().lock().unwrap();

    let samp_rate = ad9361_samp_rate / ip.spectrometer_input_decimation() as f64;
    let input = ip.spectrometer_input();
    // Clamp số integrations vào khoảng [1, MAX_INTEGRATIONS]
    let num_integrations = ip
        .spectrometer_number_integrations()
        .clamp(1, MAX_INTEGRATIONS);
    let mode = ip.spectrometer_mode();
    let fft_size = ip.spectrometer_fft_size();
    drop(ip);

    // Cập nhật config để lần run kế tiếp buffer_u64fp_to_f32 tính scale đúng
    state
        .spectrometer_config()
        .set_samp_rate_mode(samp_rate as f32, mode);

    // Tính output sampling frequency
    let output_sf = samp_rate / (f64::from(fft_size) * f64::from(num_integrations));

    Ok(Spectrometer {
        input,
        input_sampling_frequency: samp_rate,
        output_sampling_frequency: output_sf,
        number_integrations: num_integrations,
        fft_size,
        mode,
    })
}

/// Handler trả về Spectrometer JSON
async fn get_spectrometer_json(state: &AppState) -> Result<Json<Spectrometer>, JsonError> {
    spectrometer_json(state)
        .await
        .map_err(JsonError::server_error)
        .map(Json)
}

/// Route GET /api/spectrometer
pub async fn get_spectrometer(
    State(state): State<AppState>,
) -> Result<Json<Spectrometer>, JsonError> {
    get_spectrometer_json(&state).await
}

/// Cập nhật cấu hình spectrometer (PATCH)
async fn update_spectrometer(
    state: &AppState,
    patch: &PatchSpectrometer,
) -> Result<(), JsonError> {
    // Lấy sample rate từ AD9361
    let ad9361_samp_rate = state
        .ad9361_samp_rate()
        .await
        .map_err(JsonError::server_error)?;

    // Thay input nếu có
    if let Some(input) = &patch.input {
        state
            .ip_core()
            .lock()
            .unwrap()
            .set_spectrometer_input(*input, ad9361_samp_rate)
            .map_err(JsonError::client_error_alert)?;
    }

    // Thay mode nếu có
    if let Some(mode) = &patch.mode {
        state
            .ip_core()
            .lock()
            .unwrap()
            .set_spectrometer_mode(*mode);
    }

    // Thay fft_size (chỉ cập nhật config)
    if let Some(new_fft) = patch.fft_size {
        state
            .spectrometer_config()
            .set_fft_size(new_fft);
    }

    // Lấy lại FFT size sau khi (có thể) đã đổi
    let fft_size = state.spectrometer_config().fft_size();

    match patch {
        // Nếu user chỉ thay number_integrations
        PatchSpectrometer {
            number_integrations: Some(n_ref),
            ..
        } => {
            // *n_ref là u32, clamp xong vẫn là u32
            let n = (*n_ref).clamp(1, MAX_INTEGRATIONS);
            state
                .ip_core()
                .lock()
                .unwrap()
                .set_spectrometer_number_integrations(n)
                .map_err(JsonError::client_error)?;
        }

        // Nếu user thay output_sampling_frequency ⇒ tính ngược ra integrations
        PatchSpectrometer {
            output_sampling_frequency: Some(out_freq),
            ..
        } => {
            let mut ip = state.ip_core().lock().unwrap();
            let in_freq = ad9361_samp_rate / ip.spectrometer_input_decimation() as f64;

            // Tính số tích phân rồi clamp
            let num = (in_freq / (f64::from(fft_size) * *out_freq))
                .round()
                .clamp(1.0, f64::from(MAX_INTEGRATIONS)) as u32;

            ip.set_spectrometer_number_integrations(num)
                .map_err(JsonError::client_error)?;
        }

        // Nếu user chỉ thay fft_size thì ở trên đã set rồi, không cần làm gì thêm
        PatchSpectrometer {
            fft_size: Some(_),
            ..
        } => {}

        // Các trường khác bỏ qua
        _ => {}
    }

    Ok(())
}

/// Route PATCH /api/spectrometer
pub async fn patch_spectrometer(
    State(state): State<AppState>,
    Json(patch): Json<PatchSpectrometer>,
) -> Result<Json<Spectrometer>, JsonError> {
    update_spectrometer(&state, &patch).await?;
    get_spectrometer_json(&state).await
}
