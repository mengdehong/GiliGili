const $ = id => document.getElementById(id)
let frame = document.querySelector('iframe')
const slider = document.querySelector('#split input')
const viewport = $('viewport')
const screenBox = $('screen')
const udid = 'emulator-5588'
const ws = 'ws://' + location.host + '/stream'
const stream = '/player#!' + new URLSearchParams({ action: 'stream', udid, player: 'webcodecs', ws })
const shots = []
let selected, pinned, timer, zoom, busy
let mode = 'live'
let video = { width: 2560, height: 1600 }

for (const el of document.querySelectorAll('[data-icon]')) {
    el.style.setProperty('--icon', 'url(/icons/' + el.dataset.icon + '.svg)')
    if (!el.textContent) el.setAttribute('aria-label', el.title)
}

function notice(message, action) {
    clearTimeout(timer)
    $('notice').hidden = false
    $('notice').textContent = message
    $('notice').onclick = () => {
        $('notice').hidden = true
        action?.()
    }
    timer = setTimeout(() => $('notice').hidden = true, 3500)
}

const release = $('release')
const releaseTitle = release.title
const progress = new EventSource('/release')
progress.onmessage = event => {
    const { state, label } = JSON.parse(event.data)
    release.disabled = state === 'running'
    release.dataset.state = state
    release.textContent = release.disabled ? label + '中…' : label || '更新 Release'
    release.title = state === 'failed' ? label + '，点击重试。原应用数据已保留' : releaseTitle
}
progress.onerror = () => {
    release.disabled = true
    release.hidden = progress.readyState === EventSource.CLOSED
    release.title = '验收服务连接已断开'
    release.dataset.state = 'offline'
    release.textContent = '更新 Release'
}
release.onclick = async () => {
    release.disabled = true
    try {
        const response = await fetch('/release', { method: 'POST' })
        if (!response.ok && response.status !== 409) throw new Error()
    } catch {
        release.disabled = progress.readyState !== EventSource.OPEN || release.dataset.state === 'running'
        notice('无法确认更新状态，请检查验收服务')
    }
}

function layout() {
    const { width, height } = mode === 'live' ? video : selected
    const padding = parseFloat(getComputedStyle(viewport).padding) * 2
    const fit = Math.min((viewport.clientWidth - padding) / width, (viewport.clientHeight - padding) / height)
    const scale = zoom ? zoom / devicePixelRatio : Math.max(0.01, fit)
    screenBox.style.width = Math.round(width * scale) + 'px'
    screenBox.style.height = Math.round(height * scale) + 'px'
    $('resolution').textContent = width + ' × ' + height
    $('grid').style.backgroundSize = (32 * scale) + 'px ' + (32 * scale) + 'px'
    $('fit').textContent = zoom ? Math.round(zoom * 100) + '%' : '适应'
    $('actual').setAttribute('aria-pressed', zoom === 1)
    $('minus').disabled = zoom === 0.25
    $('plus').disabled = zoom === 4
}

function magnify(value) {
    const x = (viewport.scrollLeft + viewport.clientWidth / 2) / viewport.scrollWidth
    const y = (viewport.scrollTop + viewport.clientHeight / 2) / viewport.scrollHeight
    zoom = value
    layout()
    viewport.scrollLeft = viewport.scrollWidth * x - viewport.clientWidth / 2
    viewport.scrollTop = viewport.scrollHeight * y - viewport.clientHeight / 2
}

function step(direction) {
    const width = mode === 'live' ? video.width : selected.width
    const current = zoom || screenBox.offsetWidth * devicePixelRatio / width
    magnify(Math.min(4, Math.max(0.25, Math.round(current * 4 + direction) / 4)))
}

new ResizeObserver(layout).observe(viewport)
$('fit').onclick = () => magnify(null)
$('actual').onclick = () => magnify(1)
$('plus').onclick = () => step(1)
$('minus').onclick = () => step(-1)
$('toggleGrid').onclick = () => {
    $('grid').hidden = !$('grid').hidden
    $('toggleGrid').setAttribute('aria-pressed', !$('grid').hidden)
}
$('fullscreen').onclick = async () => {
    try {
        if (document.fullscreenElement) await document.exitFullscreen()
        else await document.documentElement.requestFullscreen()
    } catch {
        notice('请使用浏览器的全屏功能')
    }
}

function shortcut(event) {
    if (event.ctrlKey || event.metaKey || event.altKey || event.repeat || event.isComposing) return
    const id = { c: 'capture', f: 'fullscreen', g: 'toggleGrid', 0: 'fit', 1: 'actual', escape: 'live' }[event.key.toLowerCase()]
    if (id) {
        event.preventDefault()
        $(id).click()
    }
}
window.addEventListener('keydown', shortcut)

function connection(online, message) {
    document.body.classList.toggle('online', online)
    $('waiting').textContent = message
    $('waiting').hidden = online || mode !== 'live'
    frame.inert = !online || mode !== 'live'
}

let timeout
window.addEventListener('message', event => {
    if (event.source !== frame.contentWindow || event.origin !== location.origin) return
    if (event.data !== 'connected' && event.data !== 'disconnected') return
    clearTimeout(timeout)
    if (event.data === 'connected') connection(true, '')
    if (event.data === 'disconnected') connection(false, '串流已断开，正在重连…')
})

function updateSize() {
    const canvas = frame.contentDocument.querySelector('.video-layer[width][height]')
    if (!canvas?.width || !canvas.height) return
    if (video.width === canvas.width && video.height === canvas.height) return
    video = { width: canvas.width, height: canvas.height }
    if (mode === 'live') layout()
}

const dimensions = new MutationObserver(updateSize)
function playerReady() {
    const doc = frame.contentDocument
    doc.addEventListener('keydown', shortcut)
    doc.addEventListener('wheel', event => {
        if (!zoom || !event.altKey) return
        event.preventDefault()
        event.stopImmediatePropagation()
        viewport.scrollBy(event.deltaX, event.deltaY)
    }, { capture: true, passive: false })
    dimensions.observe(doc.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['width', 'height'] })
    updateSize()
}

function connect() {
    clearTimeout(timeout)
    connection(false, '正在连接平板…')
    if (!window.VideoDecoder) {
        connection(false, '请使用支持 WebCodecs 的 Chrome 浏览器')
        return
    }
    dimensions.disconnect()
    const previous = frame
    frame = previous.cloneNode(false)
    frame.onload = playerReady
    frame.src = stream
    previous.replaceWith(frame)
    timeout = setTimeout(() => connection(false, '连接超时，请检查 18088 串流和模拟器后重连'), 10000)
    command('rotation')
}
$('reconnect').onclick = connect

function matches(a, b) {
    return a !== b && a.width === b?.width && a.height === b?.height
}

function show(next) {
    if (next !== 'live' && !shots.length) return notice('按 C 截取第一张原图')
    if (next === 'compare') {
        if (pinned && selected !== pinned && !matches(selected, pinned)) return notice('当前截图和基准尺寸不同，请重新选择')
        if (!pinned || selected === pinned) {
            const other = shots.find(shot => matches(selected, shot))
            if (!other) return notice('请再截一张相同尺寸的画面')
            if (pinned) selected = other
            else pinned = other
        }
        if (mode !== 'compare') {
            slider.value = 50
            slider.oninput()
        }
    }
    mode = next
    const live = mode === 'live'
    const compare = mode === 'compare'
    for (const id of ['live', 'photos', 'compare']) $(id).setAttribute('aria-pressed', id === mode)
    for (const id of ['controls', 'rotation']) $(id).hidden = !live
    for (const id of ['strip', 'review', 'current', 'timestamp']) $(id).hidden = live
    frame.style.visibility = live ? 'visible' : 'hidden'
    frame.inert = !live || !document.body.classList.contains('online')
    $('waiting').hidden = !live || document.body.classList.contains('online')
    $('baseline').hidden = $('split').hidden = !compare
    $('count').textContent = shots.length
    $('notice').hidden = true
    if (live) {
        $('strip').replaceChildren()
        $('current').removeAttribute('src')
        $('download').removeAttribute('href')
    } else {
        $('current').src = selected.url
        $('timestamp').textContent = compare ? pinned.time + '  /  ' + selected.time : selected.time
        $('pin').textContent = compare ? '交换左右' : pinned === selected ? '取消基准' : '设为基准'
        $('download').href = selected.url
        $('download').download = selected.name
        $('strip').replaceChildren(...shots.map(shot => {
            const button = document.createElement('button')
            button.setAttribute('aria-pressed', selected === shot)
            button.title = shot.name
            const image = new Image()
            image.src = shot.url
            image.alt = ''
            button.append(image, (shot === pinned ? '基准 · ' : '') + shot.time)
            button.onclick = () => {
                selected = shot
                show(compare && matches(shot, pinned) ? 'compare' : 'photos')
            }
            return button
        }))
        $('strip').querySelector('[aria-pressed=true]').scrollIntoView({ block: 'nearest', inline: 'nearest' })
    }
    if (compare) $('baseline').src = pinned.url
    else $('baseline').removeAttribute('src')
    layout()
}

for (const id of ['live', 'photos', 'compare']) $(id).onclick = () => show(id)
slider.oninput = () => screenBox.style.setProperty('--position', slider.value + '%')
slider.oninput()
$('pin').onclick = () => {
    if (mode === 'compare') [selected, pinned] = [pinned, selected]
    else pinned = pinned === selected ? null : selected
    show(mode)
}
function discard(shot) {
    shots.splice(shots.indexOf(shot), 1)
    URL.revokeObjectURL(shot.url)
    if (shot === pinned) pinned = null
}
$('remove').onclick = () => {
    discard(selected)
    selected = shots[0]
    show(selected ? 'photos' : 'live')
}

async function addImage(blob, name, date) {
    const url = URL.createObjectURL(blob)
    const image = new Image()
    image.src = url
    try {
        await image.decode()
    } catch (error) {
        URL.revokeObjectURL(url)
        throw error
    }
    const time = date.toTimeString().slice(0, 8)
    const shot = { url, time, name, width: image.naturalWidth, height: image.naturalHeight }
    shots.unshift(shot)
    if (shots.length > 12) discard(shots.findLast(shot => shot !== pinned && shot !== selected))
    return shot
}

$('import').onclick = () => $('file').click()
$('file').onchange = async () => {
    const file = $('file').files[0]
    if (!file) return
    $('file').value = ''
    if (file.type !== 'image/png' || file.size > 20 * 1024 * 1024) return notice('请选择不超过 20 MB 的 PNG')
    try {
        pinned = await addImage(file, file.name, new Date(file.lastModified))
        if (matches(pinned, selected)) {
            show('compare')
        } else {
            selected = pinned
            show('photos')
            notice('基准已导入 · 返回实时画面', () => show('live'))
        }
    } catch {
        notice('无法读取这张 PNG')
    }
}

async function capture(response) {
    const date = new Date()
    const name = 'GiliGili-' + date.toISOString().replaceAll(':', '-') + '.png'
    selected = await addImage(await response.blob(), name, date)
    show(mode === 'live' ? 'live' : 'photos')
    notice('已截取 ' + selected.width + ' × ' + selected.height + ' PNG · 查看', () => show('photos'))
}

async function command(action) {
    if (busy) return
    busy = true
    const buttons = document.querySelectorAll('[data-action], #capture')
    for (const button of buttons) button.disabled = true
    if (action === 'capture') $('capture').textContent = '截取中'
    try {
        const response = await fetch('/' + action, { method: 'POST' })
        if (!response.ok) throw new Error()
        if (action === 'capture') return await capture(response)
        if (action === 'rotation') {
            const state = await response.text()
            if (!/^(free|lock [0-3])$/.test(state)) throw new Error()
            action = state === 'free' ? 'auto' : /[13]$/.test(state) ? 'portrait' : 'landscape'
        }
        if (['landscape', 'portrait', 'auto'].includes(action)) {
            for (const button of $('rotation').children) {
                button.setAttribute('aria-pressed', button.dataset.action === action)
            }
        }
    } catch {
        notice('设备操作失败，请检查 ADB 连接后重试')
    } finally {
        busy = false
        $('capture').textContent = '截图'
        for (const button of buttons) button.disabled = false
    }
}
for (const el of document.querySelectorAll('[data-action]')) el.onclick = () => command(el.dataset.action)
$('capture').onclick = () => command('capture')
connect()
