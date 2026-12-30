import type { APIRoute } from 'astro';

const html = `<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1">
  <meta name="color-scheme" content="dark light">
  <title>GiliGili Interactive Runtime</title>
  <style>
    html, body {
      margin: 0;
      padding: 0;
      width: 100%;
      height: 100%;
      overflow: hidden;
      background: #202429;
      color: #eceff1;
      font-family: Inter, -apple-system, BlinkMacSystemFont, "PingFang SC", "Noto Sans CJK SC", "Microsoft YaHei", sans-serif;
      -webkit-font-smoothing: antialiased;
    }
    #demo-root {
      position: fixed;
      inset: 0;
      width: 100%;
      height: 100%;
      overflow: hidden;
    }
  </style>
</head>
<body>
  <div id="demo-root"></div>
  <script type="module">
    if (typeof ResizeObserverEntry !== 'undefined') {
      try {
        delete ResizeObserverEntry.prototype.devicePixelContentBoxSize;
      } catch {}
    }

    let currentHandle = null;
    let currentModule = null;
    let currentTarget = null;
    let currentOptions = null;

    function resolveMounter(mod, target) {
      if (target === 'nsh') {
        return mod.mountNshApp || mod.mountApp || mod.mount || mod.default;
      }
      return mod.mountGpuiApp || mod.mountApp || mod.mount || mod.default;
    }

    async function invokeUnmount() {
      if (!currentHandle) return;
      const handle = currentHandle;
      currentHandle = null;
      if (typeof handle === 'function') {
        await handle();
      } else if (typeof handle.unmount === 'function') {
        await handle.unmount();
      } else if (typeof handle.destroy === 'function') {
        await handle.destroy();
      } else if (typeof handle.dispose === 'function') {
        await handle.dispose();
      }
    }

    window.__giligiliCheck = async function(entryUrl, target) {
      const mod = await import(entryUrl);
      const fn = target === 'gpui'
        ? (mod.checkGpuiCapability || mod.checkCapability || mod.probeCapability)
        : (mod.checkNshCapability || mod.checkCapability || mod.probeCapability);
      if (typeof fn === 'function') {
        return await fn();
      }
      return null;
    };

    window.__giligiliMount = async function(config) {
      const { target, entryUrl, options, onProgress } = config;
      const root = document.getElementById('demo-root');
      if (typeof onProgress === 'function') {
        onProgress('正在加载 WebAssembly 客户端模块…', 45);
      }
      const mod = await import(entryUrl);
      const mounter = resolveMounter(mod, target);
      if (typeof mounter !== 'function') {
        throw new Error('未找到客户端挂载入口 (' + target + ')');
      }
      await invokeUnmount();
      root.replaceChildren();
      if (typeof onProgress === 'function') {
        onProgress('正在初始化离线演示会话…', 78);
      }
      currentModule = mod;
      currentTarget = target;
      currentOptions = { ...options };
      currentHandle = await mounter(root, currentOptions);
      window.focus();
      const canvas = root.querySelector('canvas');
      if (canvas && typeof canvas.focus === 'function') {
        canvas.focus({ preventScroll: true });
      }
      if (typeof onProgress === 'function') {
        onProgress('客户端已就绪', 100);
      }
      return {
        ok: true,
        target,
        capabilities: currentHandle && currentHandle.capabilities ? currentHandle.capabilities : null,
      };
    };

    window.__giligiliUpdate = async function(nextOptions) {
      const prevKind = currentOptions ? currentOptions.deviceKind : null;
      currentOptions = { ...(currentOptions || {}), ...(nextOptions || {}) };
      window.dispatchEvent(new Event('resize'));
      if (!currentHandle) return false;
      if (typeof currentHandle.update === 'function') {
        await currentHandle.update(currentOptions);
        return true;
      }
      if (nextOptions && nextOptions.deviceKind && nextOptions.deviceKind !== prevKind) {
        if (typeof currentHandle.setDeviceKind === 'function') {
          await currentHandle.setDeviceKind(nextOptions.deviceKind);
        } else if (typeof currentHandle.setIdiom === 'function') {
          await currentHandle.setIdiom(nextOptions.deviceKind === 'tablet' ? 'pad' : 'phone');
        }
      }
      if (nextOptions && (nextOptions.theme === 'dark' || nextOptions.theme === 'light')) {
        if (typeof currentHandle.setTheme === 'function') {
          await currentHandle.setTheme(nextOptions.theme);
        } else if (typeof currentHandle.setDark === 'function') {
          await currentHandle.setDark(nextOptions.theme === 'dark');
        }
      }
      if (typeof currentHandle.resize === 'function') {
        await currentHandle.resize();
      }
      return true;
    };

    window.__giligiliUnmount = invokeUnmount;
  </script>
</body>
</html>
`;

export const GET: APIRoute = () => {
  return new Response(html, {
    headers: {
      'Content-Type': 'text/html; charset=utf-8',
    },
  });
};
