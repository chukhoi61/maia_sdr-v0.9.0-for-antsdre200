import init, { maia_wasm_start, maia_resize_canvases } from "./pkg/maia_wasm.js";

// Trạng thái resize
let isResizing = false;
let startY = 0;
let startWaterfallHeight = 0;
let startSpectrumHeight = 0;
let splitRatio = 0.5; // tỉ lệ chia ban đầu 50/50

// Đồng bộ nội bộ resolution với CSS size (1:1, no DPR)
function setCanvasResolution(canvas) {
  canvas.width  = canvas.clientWidth;
  canvas.height = canvas.clientHeight;
  console.log(
    `Canvas ${canvas.id}: CSS=${canvas.clientWidth}x${canvas.clientHeight}, ` +
    `Internal=${canvas.width}x${canvas.height}`
  );
}

// Chia đều hoặc theo splitRatio
function initialSplit() {
  const container = document.querySelector('.canvas-container');
  const handle    = document.getElementById('resize-handle');
  if (!container || !handle) return;

  const wfCanvas = document.getElementById('waterfall-canvas');
  const spCanvas = document.getElementById('spectrum-canvas');
  const avail    = container.clientHeight - handle.clientHeight;

  const wfH = avail * splitRatio;
  const spH = avail - wfH;

  wfCanvas.style.height = `${wfH}px`;
  spCanvas.style.height = `${spH}px`;

  setCanvasResolution(wfCanvas);
  setCanvasResolution(spCanvas);
  maia_resize_canvases();
}

// Cập nhật khi window resize, giữ tỉ lệ
function handleWindowResize() {
  const container = document.querySelector('.canvas-container');
  const handle    = document.getElementById('resize-handle');
  if (!container || !handle) return;

  const wfCanvas = document.getElementById('waterfall-canvas');
  const spCanvas = document.getElementById('spectrum-canvas');
  const avail    = container.clientHeight - handle.clientHeight;

  const wfH = avail * splitRatio;
  const spH = avail - wfH;

  wfCanvas.style.height = `${wfH}px`;
  spCanvas.style.height = `${spH}px`;

  setCanvasResolution(wfCanvas);
  setCanvasResolution(spCanvas);
  maia_resize_canvases();
}

// Thiết lập xử lý kéo handle
function setupResizeHandle() {
  const handle   = document.getElementById('resize-handle');
  const wfCanvas = document.getElementById('waterfall-canvas');
  const spCanvas = document.getElementById('spectrum-canvas');
  const container= document.querySelector('.canvas-container');
  if (!handle || !wfCanvas || !spCanvas || !container) return;

  handle.addEventListener('mousedown', e => {
    e.preventDefault();
    isResizing = true;
    // Tắt flex auto-sizing để style.height có hiệu lực
    wfCanvas.style.flex = '0 0 auto';
    spCanvas.style.flex = '0 0 auto';

    startY = e.clientY;
    startWaterfallHeight = wfCanvas.clientHeight;
    startSpectrumHeight = spCanvas.clientHeight;

    document.body.style.cursor = 'ns-resize';
    document.body.style.userSelect = 'none';
  });

  window.addEventListener('mousemove', e => {
    if (!isResizing) return;
    e.preventDefault();

    const dy = e.clientY - startY;
    const avail = container.clientHeight - handle.clientHeight;
    const minH  = avail * 0.1;
    let newWf = startWaterfallHeight + dy;
    newWf = Math.max(minH, Math.min(avail - minH, newWf));
    const newSp = avail - newWf;

    // Cập nhật split ratio
    splitRatio = newWf / avail;

    // CSS layout
    wfCanvas.style.height = `${newWf}px`;
    spCanvas.style.height = `${newSp}px`;

    // Internal resolution
    setCanvasResolution(wfCanvas);
    setCanvasResolution(spCanvas);

    // Notify WASM
    maia_resize_canvases();
  });

  window.addEventListener('mouseup', () => {
    if (isResizing) {
      isResizing = false;
      // Khôi phục flex auto-sizing
      wfCanvas.style.flex = '1 1 auto';
      spCanvas.style.flex = '1 1 auto';

      document.body.style.cursor = '';
      document.body.style.userSelect = '';
    }
  });

  // TODO: Thêm touch events nếu cần
}

async function run() {
  await init();
  maia_wasm_start();

  initialSplit();
  setupResizeHandle();
  window.addEventListener('resize', handleWindowResize);
}

run();
