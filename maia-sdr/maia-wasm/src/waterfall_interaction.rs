//! User interaction with the waterfall.
//!
//! Implements the actions performed by the user to control the waterfall, such
//! as zooming or dragging to pan in frequency.

use crate::pointer::{PointerGesture, PointerTracker};
use crate::render::RenderEngine;
use crate::ui::Ui;
use crate::waterfall::Waterfall;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, PointerEvent, WheelEvent, Window};

/// Waterfall interaction controller.
#[derive(Clone)]
pub struct WaterfallInteraction {
    window: Rc<Window>,
    canvas: Rc<HtmlCanvasElement>,
    render_engine: Rc<RefCell<RenderEngine>>,
    waterfall: Rc<RefCell<Waterfall>>,
    pointer_tracker: Rc<RefCell<PointerTracker>>,
    ui: Rc<RefCell<Option<Ui>>>,
    center_freq_overflow: Rc<RefCell<f32>>,
    drag_series: Rc<Cell<Option<Drag>>>,
    // THÊM: Reference to all waterfalls để sync
    all_waterfalls: Rc<RefCell<Vec<Rc<RefCell<Waterfall>>>>>,
}

#[derive(Copy, Clone)]
struct Drag {
    series_id: u8,
    object: DragObject,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum DragObject {
    Waterfall,
    Channel,
}

impl WaterfallInteraction {
    /// Creates a waterfall interaction controller.
    pub fn new(
        window: Rc<Window>,
        canvas: Rc<HtmlCanvasElement>,
        render_engine: Rc<RefCell<RenderEngine>>,
        waterfall: Rc<RefCell<Waterfall>>,
    ) -> Result<WaterfallInteraction, JsValue> {
        // Set the canvas default cursor to crosshair. This is overridden by
        // some of the methods below.
        canvas.style().set_property("cursor", "crosshair")?;

        let interaction = WaterfallInteraction {
            window,
            canvas,
            render_engine,
            waterfall,
            pointer_tracker: Rc::new(RefCell::new(PointerTracker::new())),
            ui: Rc::new(RefCell::new(None)),
            center_freq_overflow: Rc::new(RefCell::new(0.0)),
            drag_series: Rc::new(Cell::new(None)),
            all_waterfalls: Rc::new(RefCell::new(Vec::new())),
        };
        interaction.set_callbacks();
        Ok(interaction)
    }

    /// THÊM: Set all waterfalls để đồng bộ
    pub fn set_all_waterfalls(&mut self, waterfalls: Vec<Rc<RefCell<Waterfall>>>) {
        *self.all_waterfalls.borrow_mut() = waterfalls;
    }

    /// Sets the [`Ui`] object associated to the waterfall.
    pub fn set_ui(&mut self, ui: Ui) {
        self.ui.borrow_mut().replace(ui);
    }

    fn set_callbacks(&self) {
        // We leak all the closures produced by self to prevent them from being
        // dropped immediately.
        self.resize_canvas()();
        self.window
            .set_onresize(Some(self.onresize().into_js_value().unchecked_ref()));

        self.canvas
            .set_onwheel(Some(self.onwheel().into_js_value().unchecked_ref()));

        self.canvas
            .set_onpointerdown(Some(self.onpointerdown().into_js_value().unchecked_ref()));
        let onpointerup = self.onpointerup();
        self.canvas
            .set_onpointercancel(Some(onpointerup.as_ref().unchecked_ref()));
        self.canvas
            .set_onpointerout(Some(onpointerup.as_ref().unchecked_ref()));
        self.canvas
            .set_onpointerleave(Some(onpointerup.as_ref().unchecked_ref()));
        self.canvas
            .set_onpointerup(Some(onpointerup.into_js_value().unchecked_ref()));

        self.canvas
            .set_onpointermove(Some(self.onpointermove().into_js_value().unchecked_ref()));
    }

    fn resize_canvas(&self) -> impl Fn() {
        let render_engine = Rc::clone(&self.render_engine);
        let waterfall = Rc::clone(&self.waterfall);
        move || {
            let mut engine = render_engine.borrow_mut();
            engine.resize_canvas().unwrap();
            waterfall.borrow_mut().resize_canvas(&mut engine).unwrap();
        }
    }

    fn onresize(&self) -> Closure<dyn Fn()> {
        Closure::new(self.resize_canvas())
    }

    fn clamp_zoom(zoom: f32) -> f32 {
        let min_zoom = 1.0;
        let max_zoom = 128.0;
        zoom.clamp(min_zoom, max_zoom)
    }

    fn clamp_center_frequency(frequency: f32, zoom: f32) -> f32 {
        let max_freq = 1.0 - 1.0 / zoom;
        frequency.clamp(-max_freq, max_freq)
    }

    fn units_per_px(render_engine: &RenderEngine, waterfall: &Waterfall) -> f32 {
        let canvas_width = render_engine.canvas_dims().css_pixels().0;
        let width_units = 2.0 / waterfall.get_zoom();
        width_units / canvas_width as f32
    }

    fn apply_dilation(
        canvas: &HtmlCanvasElement,
        render_engine: &RenderEngine,
        waterfall: &mut Waterfall,
        dilation: f32,
        center: i32,
    ) {
        // 'center' uses client coordinates so we need to shift it according
        // to the client coordinates for the canvas origin.
        let center = center - canvas.get_bounding_client_rect().x().round() as i32;

        let zoom = waterfall.get_zoom();
        let new_zoom = Self::clamp_zoom(dilation * zoom);
        if new_zoom == zoom {
            return;
        }
        let units_per_px = Self::units_per_px(render_engine, waterfall);
        let freq = waterfall.get_center_frequency();
        let center = freq + center as f32 * units_per_px - 1.0 / zoom;
        let freq = ((dilation - 1.0) * center + freq) / dilation;
        let freq = Self::clamp_center_frequency(freq, new_zoom);
        waterfall.set_zoom(new_zoom);
        waterfall.set_center_frequency(freq);
    }

    fn onwheel(&self) -> Closure<dyn Fn(WheelEvent)> {
        let render_engine = Rc::clone(&self.render_engine);
        let waterfall = Rc::clone(&self.waterfall);
        let canvas = Rc::clone(&self.canvas);
        let all_waterfalls = Rc::clone(&self.all_waterfalls);
        
        Closure::new(move |event: WheelEvent| {
            event.prevent_default();
            let dilation = (-1e-3 * event.delta_y() as f32).exp();
            let center = event.client_x();
            
            // FIXED: Áp dụng zoom cho TẤT CẢ waterfalls
            let waterfalls = all_waterfalls.borrow();
            if waterfalls.is_empty() {
                // Fallback: chỉ áp dụng cho waterfall hiện tại
                Self::apply_dilation(
                    &canvas,
                    &render_engine.borrow(),
                    &mut waterfall.borrow_mut(),
                    dilation,
                    center,
                );
            } else {
                // Áp dụng cho tất cả waterfalls
                for wf in waterfalls.iter() {
                    Self::apply_dilation(
                        &canvas,
                        &render_engine.borrow(),
                        &mut wf.borrow_mut(),
                        dilation,
                        center,
                    );
                }
            }
        })
    }

    fn onpointerdown(&self) -> Closure<dyn Fn(PointerEvent)> {
        let canvas = Rc::clone(&self.canvas);
        let pointer_tracker = Rc::clone(&self.pointer_tracker);
        Closure::new(move |event: PointerEvent| {
            canvas.style().set_property("cursor", "col-resize").unwrap();
            pointer_tracker.borrow_mut().on_pointer_down(event);
        })
    }

    fn onpointerup(&self) -> Closure<dyn Fn(PointerEvent)> {
        let interaction = self.clone();
        Closure::new(move |event: PointerEvent| {
            let mut pointer_tracker = interaction.pointer_tracker.borrow_mut();
            pointer_tracker.on_pointer_up(event);
            if !pointer_tracker.has_active_pointers() {
                interaction
                    .canvas
                    .style()
                    .set_property("cursor", "crosshair")
                    .unwrap();
                // Reset frequency overflow when we release.
                *interaction.center_freq_overflow.borrow_mut() = 0.0;
            }
        })
    }

    fn onpointermove(&self) -> Closure<dyn Fn(PointerEvent)> {
        let interaction = self.clone();
        Closure::new(move |event: PointerEvent| {
            if let Some(gesture) = interaction
                .pointer_tracker
                .borrow_mut()
                .on_pointer_move(event)
            {
                interaction.process_gesture(gesture).unwrap();
            }
        })
    }

    fn process_gesture(&self, gesture: PointerGesture) -> Result<(), JsValue> {
        match gesture {
            PointerGesture::Drag {
                dx, x0, series_id, ..
            } => {
                // NOTE: borrow a RefMut only to inspect current waterfall state,
                // but release it before doing writes to all_waterfalls to avoid double borrows.
                let units_per_px;
                {
                    let waterfall = self.waterfall.borrow();
                    units_per_px = Self::units_per_px(&self.render_engine.borrow(), &*waterfall);
                }

                // check if this belongs to the current drag series or if it is a new drag
                let new_drag = self
                    .drag_series
                    .get()
                    .map(|drag| drag.series_id != series_id)
                    .unwrap_or(true);
                if new_drag {
                    // need one temporary borrow to decide inside_channel; release after decision
                    let object = {
                        let waterfall = self.waterfall.borrow();
                        if !waterfall.is_channel_visible() {
                            DragObject::Waterfall
                        } else {
                            // x0 uses client coordinates so we need to shift it according
                            // to the client coordinates for the canvas origin.
                            let x0 = x0 - self.canvas.get_bounding_client_rect().x().round() as i32;
                            let freq = waterfall.get_center_frequency();
                            let f0 = freq + x0 as f32 * units_per_px - 1.0 / waterfall.get_zoom();
                            let chan_freq = waterfall.get_channel_frequency_uniform();
                            let chan_width = waterfall.get_channel_width_uniform();
                            let inside_channel = (f0 - chan_freq).abs() <= chan_width;
                            if inside_channel {
                                DragObject::Channel
                            } else {
                                DragObject::Waterfall
                            }
                        }
                    };
                    self.drag_series.set(Some(Drag { series_id, object }));
                }

                let object = self.drag_series.get().unwrap().object;
                match object {
                    DragObject::Channel => {
                        // IMPORTANT: don't hold a RefMut of self.waterfall while iterating all_waterfalls
                        self.drag_channel_all(dx, units_per_px)?;
                    }
                    DragObject::Waterfall => {
                        // FIXED: Drag waterfall cho TẤT CẢ waterfalls
                        self.drag_waterfall_all(dx, units_per_px)?
                    }
                }
            }
            PointerGesture::Pinch {
                center, dilation, ..
            } => {
                // FIXED: Pinch cho TẤT CẢ waterfalls
                let all_waterfalls = self.all_waterfalls.borrow();
                if all_waterfalls.is_empty() {
                    Self::apply_dilation(
                        &self.canvas,
                        &self.render_engine.borrow(),
                        &mut self.waterfall.borrow_mut(),
                        dilation.0,
                        center.0,
                    );
                } else {
                    for wf in all_waterfalls.iter() {
                        Self::apply_dilation(
                            &self.canvas,
                            &self.render_engine.borrow(),
                            &mut wf.borrow_mut(),
                            dilation.0,
                            center.0,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// CHỈNH: đồng bộ DDC cho tất cả waterfalls (không giữ borrow lâu)
    fn drag_channel_all(
        &self,
        dx: i32,
        units_per_px: f32,
    ) -> Result<(), JsValue> {
        // Lấy UI tham chiếu
        let ui_ref = self.ui.borrow();
        let ui = ui_ref.as_ref().unwrap();

        // Lấy thông tin "main" từ waterfall hiện tại (single borrow, sau đó thả)
        let (main_chan_old, samp_main) = {
            let w = self.waterfall.borrow();
            (w.get_channel_frequency(), w.get_freq_samprate().1)
        };

        // delta fraction in normalized units (fraction of samp_rate)
        let delta_frac = f64::from(dx) * f64::from(units_per_px) * 0.5;

        // compute main new (for UI)
        let mut new_main = main_chan_old + delta_frac * samp_main;
        new_main = new_main.clamp(-0.5 * samp_main, 0.5 * samp_main);

        // Apply to all waterfalls (borrow_mut one-by-one)
        let all = self.all_waterfalls.borrow();
        if all.is_empty() {
            // fallback: apply only to current
            self.waterfall.borrow_mut().set_channel_frequency(new_main);
        } else {
            for wf in all.iter() {
                // read old channel and samp_rate from wf (borrow)
                let (old_ch, samp) = {
                    let r = wf.borrow();
                    (r.get_channel_frequency(), r.get_freq_samprate().1)
                };
                let mut new = old_ch + delta_frac * samp;
                new = new.clamp(-0.5 * samp, 0.5 * samp);
                wf.borrow_mut().set_channel_frequency(new);
            }
        }

        // Cập nhật UI sử dụng giá trị tính từ waterfall hiện tại
        ui.set_ddc_frequency(new_main)?;
        Ok(())
    }

    fn drag_waterfall(
        &self,
        waterfall: &mut Waterfall,
        dx: i32,
        units_per_px: f32,
    ) -> Result<(), JsValue> {
        let freq = waterfall.get_center_frequency() - dx as f32 * units_per_px;
        let clamped = Self::clamp_center_frequency(freq, waterfall.get_zoom());
        let mut overflow = self.center_freq_overflow.borrow_mut();
        *overflow += freq - clamped;
        let shift_threshold = 0.25;
        match self.ui.borrow().as_ref() {
            Some(ui) if overflow.abs() >= shift_threshold => {
                // Change receive frequency
                let shift = shift_threshold.copysign(*overflow);
                *overflow -= shift;
                let (fc, fs) = waterfall.get_freq_samprate();
                let new_fc = fc + 0.5 * f64::from(shift) * fs;
                ui.set_rx_frequency(new_fc as u64)?;
            }
            _ => waterfall.set_center_frequency(clamped),
        }
        Ok(())
    }

    // THÊM: Drag waterfall cho TẤT CẢ waterfalls
    fn drag_waterfall_all(
        &self,
        dx: i32,
        units_per_px: f32,
    ) -> Result<(), JsValue> {
        let all_waterfalls = self.all_waterfalls.borrow();
        
        if all_waterfalls.is_empty() {
            // Fallback: chỉ drag waterfall hiện tại
            self.drag_waterfall(&mut self.waterfall.borrow_mut(), dx, units_per_px)?;
        } else {
            // Drag TẤT CẢ waterfalls đồng thời
            // Use first waterfall as reference for clamping/overflow logic
            let (freq, zoom, (fc_ref, fs_ref)) = {
                let w = all_waterfalls[0].borrow();
                (w.get_center_frequency(), w.get_zoom(), w.get_freq_samprate())
            };
            let freq = freq - dx as f32 * units_per_px;
            let clamped = Self::clamp_center_frequency(freq, zoom);
            
            let mut overflow = self.center_freq_overflow.borrow_mut();
            *overflow += freq - clamped;
            let shift_threshold = 0.25;
            
            match self.ui.borrow().as_ref() {
                Some(ui) if overflow.abs() >= shift_threshold => {
                    // Change receive frequency
                    let shift = shift_threshold.copysign(*overflow);
                    *overflow -= shift;
                    let (fc, fs) = (fc_ref, fs_ref);
                    let new_fc = fc + 0.5 * f64::from(shift) * fs;
                    ui.set_rx_frequency(new_fc as u64)?;
                }
                _ => {
                    // Áp dụng center frequency cho TẤT CẢ waterfalls
                    for wf in all_waterfalls.iter() {
                        wf.borrow_mut().set_center_frequency(clamped);
                    }
                }
            }
        }
        Ok(())
    }
}
