let wasmReadyPromise = null;
let wasmModuleExports = null;
let realmConsumed = false;
let activeCleanup = null;

async function probeWebGpu() {
  if (typeof navigator === 'undefined' || !navigator.gpu || typeof navigator.gpu.requestAdapter !== 'function') {
    return false;
  }
  try {
    const adapter = await navigator.gpu.requestAdapter();
    return Boolean(adapter);
  } catch (_) {
    return false;
  }
}

function detectWebGl2Info() {
  if (typeof document === 'undefined') {
    return { supported: false, software: false, renderer: '' };
  }
  try {
    const probeCanvas = document.createElement('canvas');
    const gl = probeCanvas.getContext('webgl2');
    if (!gl) {
      return { supported: false, software: false, renderer: '' };
    }
    let renderer = '';
    const dbg = gl.getExtension('WEBGL_debug_renderer_info');
    if (dbg) {
      renderer = String(gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) || '');
    }
    if (!renderer) {
      renderer = String(gl.getParameter(gl.RENDERER) || '');
    }
    const software = /SwiftShader|llvmpipe|Software|Microsoft Basic Render/i.test(renderer);
    return { supported: true, software, renderer };
  } catch (_) {
    return { supported: false, software: false, renderer: '' };
  }
}

export async function checkGpuiCapability() {
  const [webgpu, glInfo] = await Promise.all([probeWebGpu(), Promise.resolve(detectWebGl2Info())]);
  const webgl2 = glInfo.supported;
  const preferWebGlForSoftware = glInfo.software && webgl2;
  const backend = preferWebGlForSoftware
    ? 'webgl2'
    : (webgpu ? 'webgpu' : (webgl2 ? 'webgl2' : null));
  const ok = Boolean(backend);
  return {
    ok,
    supported: ok,
    requiresWebGpu: false,
    backend,
    webgpu,
    webgl2,
    softwareRenderer: glInfo.software,
    reason: ok ? undefined : '当前浏览器未检测到可用的 WebGPU 或 WebGL2 图形上下文。',
  };
}

export const checkCapability = checkGpuiCapability;
export const probeCapability = checkGpuiCapability;

async function loadWasmBindings() {
  if (!wasmReadyPromise) {
    wasmReadyPromise = (async () => {
      const wasmJsUrl = new URL('./giligili-gpui.js', import.meta.url).href;
      const wasmBgUrl = new URL('./giligili-gpui_bg.wasm', import.meta.url).href;
      const bindings = await import(wasmJsUrl);
      await bindings.default({ module_or_path: wasmBgUrl });
      wasmModuleExports = bindings;
      return bindings;
    })();
  }
  return wasmReadyPromise;
}

function normalizeContainer(container) {
  if (!container) {
    throw new Error('mountGpuiApp requires a valid DOM container element');
  }
  const computed = window.getComputedStyle(container);
  if (computed.position === 'static') {
    container.style.position = 'relative';
  }
  container.style.overflow = 'hidden';
  return container;
}

async function mountInChildIframe(container, options, capabilities) {
  const frame = document.createElement('iframe');
  frame.style.border = '0';
  frame.style.width = '100%';
  frame.style.height = '100%';
  frame.style.display = 'block';
  frame.setAttribute('title', 'GiliGili GPUI Runtime');

  const hostModuleUrl = new URL('./giligili-gpui-host.js', import.meta.url).href;
  frame.srcdoc = [
    '<!doctype html><html lang="zh-CN"><head><meta charset="utf-8">',
    '<style>html,body,#root{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:#0b0d11;}</style>',
    '</head><body><div id="root"></div></body></html>',
  ].join('');

  const loaded = new Promise((resolve, reject) => {
    frame.addEventListener('load', () => resolve(), { once: true });
    frame.addEventListener('error', () => reject(new Error('GPUI iframe 容器加载失败')), { once: true });
  });
  container.replaceChildren(frame);
  await loaded;

  const childWin = frame.contentWindow;
  const childDoc = frame.contentDocument;
  if (!childWin || !childDoc) {
    throw new Error('GPUI iframe 上下文不可用');
  }
  const childMod = await childWin.eval(`import(${JSON.stringify(hostModuleUrl)})`);
  const childRoot = childDoc.getElementById('root');
  const childHandle = await childMod.mountGpuiApp(childRoot, options);

  return {
    capabilities,
    async setTheme(theme) {
      if (childHandle && typeof childHandle.setTheme === 'function') {
        await childHandle.setTheme(theme);
      }
    },
    async update(nextOptions = {}) {
      if (childHandle && typeof childHandle.update === 'function') {
        await childHandle.update(nextOptions);
      }
    },
    async resize() {
      if (childHandle && typeof childHandle.resize === 'function') {
        await childHandle.resize();
      }
    },
    async unmount() {
      if (childHandle && typeof childHandle.unmount === 'function') {
        await childHandle.unmount();
      }
      frame.remove();
    },
  };
}

export async function mountGpuiApp(container, options = {}) {
  const targetContainer = normalizeContainer(container);
  const capabilities = await checkGpuiCapability();
  if (!capabilities.ok) {
    throw new Error(capabilities.reason || '当前浏览器不支持 WebGPU 或 WebGL2');
  }

  if (activeCleanup) {
    await activeCleanup();
  }

  if (realmConsumed) {
    return mountInChildIframe(targetContainer, options, capabilities);
  }

  const bindings = await loadWasmBindings();
  realmConsumed = true;

  const capturedCanvases = new Set();
  const moveCanvasToContainer = (node) => {
    if (!node || node.nodeType !== 1) return;
    if (node.tagName === 'CANVAS' && node.parentElement === document.body) {
      capturedCanvases.add(node);
      targetContainer.appendChild(node);
    }
  };

  const observer = new MutationObserver((records) => {
    for (const record of records) {
      for (const added of record.addedNodes) {
        moveCanvasToContainer(added);
      }
    }
  });
  observer.observe(document.body, { childList: true });

  const mediaBaseUrl = typeof options.mediaBaseUrl === 'string' && options.mediaBaseUrl.trim()
    ? options.mediaBaseUrl.trim()
    : '/demo-media';
  const initialTheme = options.theme === 'light' || options.theme === 'dark'
    ? options.theme
    : 'dark';
  const backendPref = typeof options.backend === 'string' && options.backend !== 'auto'
    ? options.backend
    : (capabilities.backend === 'webgl2' ? 'webgl2' : 'auto');

  let resizeObserver = null;
  try {
    await bindings.boot_gpui_app(mediaBaseUrl, initialTheme, backendPref);
  } finally {
    for (const child of Array.from(document.body.children)) {
      moveCanvasToContainer(child);
    }
  }

  if (typeof ResizeObserver === 'function') {
    resizeObserver = new ResizeObserver(() => {
      window.dispatchEvent(new Event('resize'));
    });
    resizeObserver.observe(targetContainer);
  }

  let disposed = false;
  const cleanup = async () => {
    if (disposed) return;
    disposed = true;
    observer.disconnect();
    if (resizeObserver) {
      resizeObserver.disconnect();
      resizeObserver = null;
    }
    if (wasmModuleExports && typeof wasmModuleExports.dispose_gpui_app === 'function') {
      wasmModuleExports.dispose_gpui_app();
    }
    for (const canvas of capturedCanvases) {
      canvas.remove();
    }
    capturedCanvases.clear();
    targetContainer.replaceChildren();
    if (activeCleanup === cleanup) {
      activeCleanup = null;
    }
  };
  activeCleanup = cleanup;

  const applyTheme = (theme) => {
    if (!wasmModuleExports || typeof wasmModuleExports.set_gpui_theme !== 'function') {
      return;
    }
    if (theme === 'dark' || theme === 'light') {
      wasmModuleExports.set_gpui_theme(theme === 'dark');
    }
  };

  return {
    capabilities,
    setTheme(theme) {
      applyTheme(theme);
    },
    update(nextOptions = {}) {
      if (nextOptions && (nextOptions.theme === 'dark' || nextOptions.theme === 'light')) {
        applyTheme(nextOptions.theme);
      }
      window.dispatchEvent(new Event('resize'));
    },
    resize() {
      window.dispatchEvent(new Event('resize'));
    },
    unmount: cleanup,
    destroy: cleanup,
    dispose: cleanup,
  };
}

export const mountApp = mountGpuiApp;
export const mount = mountGpuiApp;
export default mountGpuiApp;
