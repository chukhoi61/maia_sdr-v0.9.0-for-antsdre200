#![warn(missing_docs)]

use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::{closure::Closure, prelude::*, JsCast};
use js_sys::{Array, ArrayBuffer};
use web_sys::{
    Document,
    HtmlCanvasElement,
    HtmlInputElement,
    HtmlSelectElement,
    ResizeObserver,
    Window,
    MessageEvent,
    WebSocket,
};
use std::convert::TryInto;

use crate::render::RenderEngine;
use crate::ui::Ui;
use crate::waterfall::Waterfall;
use crate::waterfall_interaction::WaterfallInteraction;
use crate::websocket::WebSocketClient;
use crate::colormap::{TURBO, VIRIDIS, INFERNO};

pub mod array_view;
pub mod colormap;
pub mod pointer;
pub mod render;
pub mod ui;
pub mod version;
pub mod waterfall;
pub mod waterfall_interaction;
pub mod websocket;

thread_local! {
    /// Lưu cặp (RenderEngine, Waterfall) để resize đồng bộ
    static RENDER_TARGETS: RefCell<Vec<(Rc<RefCell<RenderEngine>>, Rc<RefCell<Waterfall>>)>> =
        RefCell::new(Vec::new());
}

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    std::panic::set_hook(Box::new(console_error_panic_hook::hook));
    maia_wasm_start()
}

/// Gọi lại mỗi khi cần resize mọi canvas
#[wasm_bindgen]
pub fn maia_resize_canvases() {
    RENDER_TARGETS.with(|list| {
        for (eng, wf) in list.borrow().iter() {
            // 1) Cập nhật kích thước nội tại & viewport
            if let Ok(mut engine) = eng.try_borrow_mut() {
                let _ = engine.resize_canvas();
                // 2) Tái tạo VAO & texture chữ theo kích thước mới
                let _ = wf.borrow_mut().resize_canvas(&mut *engine);
            }
        }
    });
    web_sys::console::log_1(&"📐 Canvases resized".into());
}

/// Khởi ứng dụng
#[wasm_bindgen]
pub fn maia_wasm_start() -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    web_sys::console::log_1(&"🚀 Starting maia_wasm_start".into());

    let window   = Rc::new(web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?);
    let document = Rc::new(window.document().ok_or_else(|| JsValue::from_str("no document"))?);

    // 1) Lấy hai canvas
    let wf_canvas = get_canvas(&document, "waterfall-canvas")?;
    let sp_canvas = get_canvas(&document, "spectrum-canvas")?;

    // 2) Nền đen cho cả hai
    wf_canvas.style().set_property("background-color", "black")?;
    sp_canvas.style().set_property("background-color", "black")?;

    // 3) ResizeObserver lắng nghe mọi thay đổi CSS size
    {
        let cb = Closure::wrap(
            Box::new(move |_entries: Array, _obs: ResizeObserver| {
                maia_resize_canvases();
            }) as Box<dyn FnMut(Array, ResizeObserver)>
        );
        let ro = ResizeObserver::new(cb.as_ref().unchecked_ref())?;
        cb.forget();
        ro.observe(wf_canvas.as_ref());
        ro.observe(sp_canvas.as_ref());
    }

    // 4) Tạo RenderEngine + Waterfall + Interaction cho cả hai
    let (wf_engine, wf_wf, mut wf_inter) = crate::new_waterfall(&window, &document, &wf_canvas)?;
    let (sp_engine, sp_wf, mut sp_inter) = crate::new_waterfall(&window, &document, &sp_canvas)?;

    // 5) Trạng thái khởi tạo: top chỉ waterfall, bottom chỉ spectrum
    wf_wf.borrow().set_spectrum_visible(false);
    sp_wf.borrow().set_waterfall_visible(false);

    // 6) Đưa vào RENDER_TARGETS để maia_resize_canvases() sau này gọi
    RENDER_TARGETS.with(|list| {
        let mut v = list.borrow_mut();
        v.push((Rc::clone(&wf_engine), Rc::clone(&wf_wf)));
        v.push((Rc::clone(&sp_engine), Rc::clone(&sp_wf)));
    });

    // 7) WebSocket nhận FFT cho cả hai
    WebSocketClient::start_with_multiple(&window, vec![Rc::clone(&wf_wf), Rc::clone(&sp_wf)])?;
    {
        let raw_cb = Closure::wrap(
            Box::new(move |e: MessageEvent| {
                if let Ok(abuf) = e.data().dyn_into::<ArrayBuffer>() {
                    let bytes = js_sys::Uint8Array::new(&abuf);
                    let len = bytes.length() as usize;
                    let mut iq: Vec<i16> = Vec::with_capacity(len / 2);
                    for i in (0..len).step_by(2) {
                        let lo = bytes.get_index(i as u32) as u16;
                        let hi = bytes.get_index((i + 1) as u32) as u16;
                        iq.push(((hi << 8) | lo) as i16);
                    }
                    // TODO: xử lý iq nếu cần
                }
            }) as Box<dyn FnMut(_)>);
        let url = format!("ws://{}{}", window.location().host().unwrap(), "/ws/iq/raw");
        let raw_ws = WebSocket::new(&url)?;
        raw_ws.set_binary_type(web_sys::BinaryType::Arraybuffer);
        raw_ws.set_onmessage(Some(raw_cb.as_ref().unchecked_ref()));
        raw_cb.forget();
    }

    // 8) UI chính
    let ui1 = Ui::new(Rc::clone(&window), Rc::clone(&document), Rc::clone(&wf_engine), Rc::clone(&wf_wf))?;
    let ui2 = Ui::new(Rc::clone(&window), Rc::clone(&document), Rc::clone(&sp_engine), Rc::clone(&sp_wf))?;

    // 9) Colormap & FFT bins
    let waterfalls = vec![Rc::clone(&wf_wf), Rc::clone(&sp_wf)];
    let engines    = vec![Rc::clone(&wf_engine), Rc::clone(&sp_engine)];

    let colormap_sel: HtmlSelectElement = document
        .get_element_by_id("colormap_select")
        .ok_or_else(|| JsValue::from_str("no #colormap_select"))?
        .dyn_into()?;
    {
        let sel = colormap_sel.clone();
        let wfs = waterfalls.clone();
        let engs = engines.clone();
        let cb = Closure::wrap(Box::new(move |_e: web_sys::Event| {
            let data = match sel.value().as_str() {
                "Turbo"   => &TURBO,
                "Viridis" => &VIRIDIS,
                "Inferno" => &INFERNO,
                _ => &TURBO,
            };
            for (wf, eng) in wfs.iter().zip(engs.iter()) {
                let mut en = eng.borrow_mut();
                let _ = wf.borrow_mut().load_colormap(&mut *en, data);
            }
        }) as Box<dyn FnMut(_)>);
        colormap_sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        cb.forget();
    }

    let fft_bins: HtmlSelectElement = document
        .get_element_by_id("fft_bins")
        .ok_or_else(|| JsValue::from_str("no #fft_bins"))?
        .dyn_into()?;
    {
        let sel = fft_bins.clone();
        let wfs = waterfalls.clone();
        let engs = engines.clone();
        let cb = Closure::wrap(Box::new(move |_e: web_sys::Event| {
            let bins = sel.value().parse::<usize>().unwrap_or(4096);
            for (wf, eng) in wfs.iter().zip(engs.iter()) {
                wf.borrow_mut().set_fft_bins(bins, &mut *eng.borrow_mut());
            }
        }) as Box<dyn FnMut(_)>);
        fft_bins.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        cb.forget();
    }

    // 10) Checkbox
    let show_wf: HtmlInputElement = document
        .get_element_by_id("waterfall_show_waterfall")
        .ok_or_else(|| JsValue::from_str("no #waterfall_show_waterfall"))?
        .dyn_into()?;
    let show_sp: HtmlInputElement = document
        .get_element_by_id("waterfall_show_spectrum")
        .ok_or_else(|| JsValue::from_str("no #waterfall_show_spectrum"))?
        .dyn_into()?;
    let show_ddc: HtmlInputElement = document
        .get_element_by_id("waterfall_show_ddc")
        .ok_or_else(|| JsValue::from_str("no #waterfall_show_ddc"))?
        .dyn_into()?;

    // 11) UI tương tác
    wf_inter.set_ui(ui1.clone());
    wf_inter.set_ui(ui2.clone());
    wf_inter.set_all_waterfalls(waterfalls.clone());
    sp_inter.set_ui(ui1.clone());
    sp_inter.set_ui(ui2.clone());
    sp_inter.set_all_waterfalls(waterfalls.clone());

    // 12) Zoom đồng bộ
    setup_synchronized_zoom(&wf_canvas, &sp_canvas, &waterfalls)?;

    // 13) Render loop chung (thay vì 2 loop riêng)
    setup_render_loop_combined(
        Rc::clone(&wf_engine),
        Rc::clone(&sp_engine),
        Rc::clone(&wf_wf),
        Rc::clone(&sp_wf),
        show_wf,
        show_sp,
        show_ddc,
    );

    web_sys::console::log_1(&"✅ maia_wasm_start completed".into());
    Ok(())
}

/// Một render-loop duy nhất xử lý cả hai canvas/engine để đảm bảo cập nhật đồng thời.
fn setup_render_loop_combined(
    wf_engine: Rc<RefCell<RenderEngine>>,
    sp_engine: Rc<RefCell<RenderEngine>>,
    wf_wf: Rc<RefCell<Waterfall>>,
    sp_wf: Rc<RefCell<Waterfall>>,
    show_wf: HtmlInputElement,
    show_sp: HtmlInputElement,
    show_ddc: HtmlInputElement,
) {
    let f = Rc::new(RefCell::new(None));
    let g = f.clone();

    *g.borrow_mut() = Some(Closure::new(move |dt: f32| {
        // Không gọi resize_canvas() mỗi frame (ResizeObserver đã lo việc này khi cần).
        // Cập nhật trạng thái hiển thị cho hai waterfalls dựa trên checkbox.
        // (synchronize UI state -> waterfalls)
        {
            // waterfall canvas
            let mut wf = wf_wf.borrow_mut();
            wf.set_waterfall_visible(show_wf.checked());
            wf.set_spectrum_visible(false);
            wf.set_channel_visible(show_ddc.checked());
        }

        {
            // spectrum canvas
            let mut sp = sp_wf.borrow_mut();
            sp.set_spectrum_visible(show_sp.checked());
            sp.set_waterfall_visible(false);
            sp.set_channel_visible(show_ddc.checked());
        }

        // Prepare + render cho từng engine, mỗi engine mượn mut trong khối riêng
        {
            let mut eng = wf_engine.borrow_mut();
            if let Err(e) = wf_wf.borrow_mut().prepare_render(&mut *eng, dt) {
                web_sys::console::error_1(&e);
            }
            if let Err(e) = eng.render() {
                web_sys::console::error_1(&e);
            }
        }

        {
            let mut eng = sp_engine.borrow_mut();
            if let Err(e) = sp_wf.borrow_mut().prepare_render(&mut *eng, dt) {
                web_sys::console::error_1(&e);
            }
            if let Err(e) = eng.render() {
                web_sys::console::error_1(&e);
            }
        }

        // Lên lịch frame tiếp theo
        request_animation_frame(f.borrow().as_ref().unwrap());
    }));

    request_animation_frame(g.borrow().as_ref().unwrap());
}

/// Đồng bộ zoom giữa hai canvas (giữ nguyên như trước)
fn setup_synchronized_zoom(
    wf_canvas: &Rc<HtmlCanvasElement>,
    sp_canvas: &Rc<HtmlCanvasElement>,
    waterfalls: &[Rc<RefCell<Waterfall>>],
) -> Result<(), JsValue> {
    let wfs = waterfalls.to_vec();
    let cb = Closure::wrap(Box::new(move |e: web_sys::WheelEvent| {
        e.prevent_default();
        let cur = wfs[0].borrow().get_zoom();
        let factor = (-e.delta_y() as f32 * 0.001).exp();
        let newz = (cur * factor).clamp(1.0, 20.0);
        for wf in &wfs {
            wf.borrow_mut().set_zoom(newz);
        }
    }) as Box<dyn FnMut(_)>);
    wf_canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref())?;
    sp_canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref())?;
    cb.forget();
    Ok(())
}

fn get_canvas(
    document: &Rc<Document>,
    id: &str,
) -> Result<Rc<HtmlCanvasElement>, JsValue> {
    Ok(Rc::new(
        document
            .get_element_by_id(id)
            .ok_or_else(|| JsValue::from_str(&format!("no #{id}")))?
            .dyn_into()?,
    ))
}

fn new_waterfall(
    window: &Rc<Window>,
    document: &Rc<Document>,
    canvas: &Rc<HtmlCanvasElement>,
) -> Result<(Rc<RefCell<RenderEngine>>, Rc<RefCell<Waterfall>>, WaterfallInteraction), JsValue> {
    let eng = Rc::new(RefCell::new(RenderEngine::new(
        Rc::clone(canvas),
        Rc::clone(window),
        document,
    )?));

    // 👇 Đồng bộ kích thước nội bộ & viewport ngay sau khi tạo Engine
    eng.borrow_mut().resize_canvas()?;

    let wf = Rc::new(RefCell::new(Waterfall::new(
        &mut eng.borrow_mut(),
        window.performance().ok_or_else(|| JsValue::from_str("no performance"))?,
    )?));

    let inter = WaterfallInteraction::new(
        Rc::clone(window),
        Rc::clone(canvas),
        Rc::clone(&eng),
        Rc::clone(&wf),
    )?;
    Ok((eng, wf, inter))
}

fn request_animation_frame(f: &Closure<dyn FnMut(f32)>) {
    web_sys::window()
        .unwrap()
        .request_animation_frame(f.as_ref().unchecked_ref())
        .unwrap();
}
