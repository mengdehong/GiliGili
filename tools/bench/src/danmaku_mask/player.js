(action, first, second, third) => {
    const root = document.querySelector('#bilibili-player, .bpx-player-container, .bilibili-player') || document;
    const api = window.player?.danmaku;
    const videos = [...root.querySelectorAll('video')].filter(node => node.videoWidth > 0);
    const video = videos.sort((a,b) => b.clientWidth * b.clientHeight - a.clientWidth * a.clientHeight)[0];
    const switches = '.bpx-player-dm-switch, .bilibili-player-video-danmaku-switch';
    const settings = '.bpx-player-dm-setting, .bilibili-player-video-danmaku-setting';
    const masks = '.bpx-player-dm-mask-wrap, .bpx-player-row-dm-wrap, .bpx-player-dm-mask, .bilibili-player-video-danmaku-mask, .bili-dm-wrap, .bpx-player-dm-wrap';
    const maskName = /智能防挡|智能防擋|避开人物|人像蒙版|smart portrait/i;
    const shown = node => {
        if (!node?.getClientRects().length) return false;
        const r = node.getBoundingClientRect();
        if (!r.width || !r.height) return false;
        for (let n = node; n && n.nodeType === 1; n = n.parentElement) {
            const style = getComputedStyle(n);
            if (style.display === 'none' || style.visibility !== 'visible' || Number(style.opacity) === 0) return false;
            if (n === root) break;
        }
        return true;
    };
    const state = node => {
        if (!node) return null;
        if (node.matches('input[type=checkbox]')) return node.checked;
        for (const name of ['aria-checked', 'aria-pressed']) {
            const value = node.getAttribute(name);
            if (value === 'true' || value === 'false') return value === 'true';
        }
        if (node.classList.contains('bpx-state-active') || node.classList.contains('bui-checkbox-checked') ||
            node.classList.contains('bui-switch-on')) return true;
        const name = node.getAttribute('title') || node.getAttribute('aria-label') || '';
        if (/^关闭弹幕|^關閉彈幕/.test(name)) return true;
        if (/^开启弹幕|^打开弹幕|^開啟彈幕/.test(name)) return false;
        return null;
    };
    const control = container => container?.querySelector('input[type=checkbox], [role=switch], [role=checkbox], [aria-checked], [aria-pressed]') || container;
    const dm = () => control(root.querySelector(switches));
    const mask = () => {
        const exact = root.querySelector('.bpx-player-dm-setting-left-mask');
        if (exact && getComputedStyle(exact).display !== 'none') return control(exact);
        const candidates = root.querySelectorAll('[class*=dmask], [class*=smart-mask], label, [role=checkbox], [role=switch]');
        for (const node of candidates) {
            const name = (node.getAttribute('title') || node.getAttribute('aria-label') || node.textContent || '').trim();
            if (name.length < 70 && maskName.test(name)) return control(node.closest('label') || node);
        }
        return null;
    };
    const overlapsVideo = node => {
        if (!shown(node) || !video) return false;
        const rect = node.getBoundingClientRect();
        const frame = video.getBoundingClientRect();
        return rect.right > Math.max(frame.left, 0) && rect.left < Math.min(frame.right, innerWidth)
            && rect.bottom > Math.max(frame.top, 0) && rect.top < Math.min(frame.bottom, innerHeight);
    };
    const apiOn = () => {
        const value = api?.isOpen?.();
        return typeof value === 'boolean' ? value : null;
    };
    const densityOptions = '.bpx-player-dm-setting-density[data-density]';
    const density = () => {
        const value = root.querySelector(`${densityOptions}.active`)?.dataset.density;
        return ['normal', 'more', 'most'].includes(value) ? value : null;
    };
    const exposures = () => {
        const value = api?.getDanmakuX?.()?.getDanmakuStatReport?.()?.dmExposureNum;
        return Number.isSafeInteger(value) && value >= 0 ? value : null;
    };
    const nonNeutral = image => {
        const encoded = image.match(/data:image\/svg\+xml;base64,([A-Za-z0-9+\/=]+)/i)?.[1];
        if (!encoded) return false;
        try {
            const svg = new DOMParser().parseFromString(atob(encoded), 'image/svg+xml');
            const paths = [...svg.querySelectorAll('path[d]')].map(path => path.getAttribute('d').trim());
            return paths.length > 1 || paths.some(path => (path.match(/[a-z]/gi) || []).length > 3);
        } catch {
            return false;
        }
    };
    const observe = () => {
        const visible = [...root.querySelectorAll('.bili-dm, .bpx-player-dm-item, .bilibili-danmaku, .bilibili-player-video-danmaku-item')].filter(overlapsVideo);
        const canvas = [...root.querySelectorAll('.bpx-player-dm-wrap canvas, .bpx-player-dm-mask-wrap canvas, .bpx-player-row-dm-wrap canvas, .bpx-player-adv-dm-wrap canvas, .bilibili-player-video-danmaku canvas')].some(shown);
        const images = [...root.querySelectorAll(masks)].flatMap(node => {
            if (!shown(node)) return [];
            const style = getComputedStyle(node);
            const image = style.maskImage || style.webkitMaskImage || 'none';
            return /url\(/.test(image) ? [image] : [];
        });
        const shaped = images.filter(nonNeutral).length;
        const dmOn = apiOn() ?? state(dm()) ?? (visible.length ? true : null);
        const maskOn = state(mask()) ?? (images.length ? true : null);
        const exposure = exposures();
        const verified = shaped > 0 && (dmOn === true || (dmOn !== false && (visible.length > 0 || canvas || exposure > 0)));
        return {danmaku_enabled: dmOn, smart_mask_enabled: maskOn,
            smart_mask_verified: verified ? 'verified' : (maskOn === false || dmOn === false ? 'inactive' : 'unverified'),
            active_danmaku_nodes: visible.length === 0 && dmOn !== false ? null : visible.length,
            cumulative_danmaku_exposures: exposure, web_density: density(),
            canvas_danmaku_visible: canvas, painted_mask_layers: images.length, non_neutral_svg_layers: shaped,
            media_secs: video?.currentTime ?? null, video_width: video?.videoWidth ?? null,
            video_height: video?.videoHeight ?? null, evidence_source: 'player DOM and computed CSS'
        };
    };
    if (action === 'observe') return observe();
    if (action === 'seek-point') {
        const track = ['.bpx-player-progress-schedule-wrap', '.bpx-player-progress-area',
            '.bpx-player-progress-wrap', '.bpx-player-progress'].map(selector => root.querySelector(selector))
            .find(node => node?.getBoundingClientRect().width > 0 && node.getBoundingClientRect().height > 0);
        const rect = track?.getBoundingClientRect();
        if (!rect || !video?.duration || first >= video.duration) return null;
        return [rect.left + rect.width * first / video.duration, rect.top + rect.height / 2];
    }
    if (action === 'player-seek') return (async () => {
        if (typeof window.player?.seek !== 'function') return false;
        await window.player.seek(first);
        window.player?.pause?.();
        return true;
    })();
    if (action === 'transport') return (async () => {
        if (!video) return false;
        if (!second) video.pause();
        if (first !== null) {
            if (first >= video.duration) return false;
            video.currentTime = first;
        }
        if (second && video.paused) await video.play();
        return video.paused === !second;
    })();
    return (async () => {
        const reveal = root.querySelector(settings);
        reveal?.dispatchEvent(new MouseEvent('mouseenter', {bubbles:true}));
        reveal?.dispatchEvent(new MouseEvent('mouseover', {bubbles:true}));
        const initial = observe();
        const update = (node, desired) => {
            const current = state(node);
            if (desired !== null && current !== null && desired !== current && !node.disabled &&
                    node.getAttribute('aria-disabled') !== 'true') node.click();
        };
        const updateDm = desired => {
            const current = apiOn();
            if (desired !== null && current !== null && current !== desired) {
                if (desired) api?.open?.();
                else api?.close?.();
            } else {
                update(dm(), desired);
            }
        };
        const updateDensity = desired => {
            const current = density();
            if (current !== null && desired !== null && current !== desired) {
                [...root.querySelectorAll(densityOptions)].find(node => node.dataset.density === desired)?.click();
            }
        };
        if (action === 'configure') {
            updateDm(first);
            if (first) {
                update(mask(), true);
                updateDensity('most');
            }
        } else {
            updateDensity(third);
            update(mask(), second);
            updateDm(first);
        }
        reveal?.dispatchEvent(new MouseEvent('mouseleave', {bubbles:true}));
        reveal?.dispatchEvent(new MouseEvent('mouseout', {bubbles:true}));
        return initial;
    })();
}
