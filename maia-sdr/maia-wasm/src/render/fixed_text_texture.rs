use std::rc::Rc;
use wasm_bindgen::JsValue;
use web_sys::WebGlTexture;

use crate::render::{RenderEngine, TextsDimensions};

/// Wrapper giữ một nhóm chữ (ví dụ tick labels) với kích thước cố định
pub struct FixedTextTexture {
    pub texts: Vec<String>,
    pub height_px: u32, // font size in CSS pixels
    pub texture: Rc<WebGlTexture>,
    pub dims: TextsDimensions,
}

impl FixedTextTexture {
    /// Tạo mới và render lần đầu
    pub fn new(
        engine: &mut RenderEngine,
        texts: Vec<String>,
        height_px: u32,
    ) -> Result<Self, JsValue> {
        let mut texture_builder = engine.create_texture()?;
        let texture_obj = texture_builder.build()?; // tuỳ API: có thể khác tên
        let texture: Rc<WebGlTexture> = texture_obj.texture(); // tuỳ theo accessor

        let dims = engine.render_texts_to_texture(&texture, &texts, height_px)?;
        Ok(Self {
            texts,
            height_px,
            texture,
            dims,
        })
    }

    /// Tái tạo lại texture khi canvas đổi kích thước hoặc cần refresh
    pub fn refresh(&mut self, engine: &mut RenderEngine) -> Result<(), JsValue> {
        self.dims = engine.render_texts_to_texture(&self.texture, &self.texts, self.height_px)?;
        Ok(())
    }
}
