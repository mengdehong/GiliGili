import { connect } from 'node:net'
import { execFile } from 'node:child_process'
import { readFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { promisify } from 'node:util'

const run = promisify(execFile)
const host = process.argv[2]
const address = '127.0.0.1:18089'
const serial = 'emulator-5588'
const adb = ['run', 'adb', '-s', serial]
const commands = new Map([
    ['/capture', [...adb, 'exec-out', 'screencap', '-p']],
    ['/open', [...adb, 'shell', 'am', 'start', '-W', '-n', 'io.github.giligili/com.longbridge.nsh.MainActivity']],
    ['/rotation', [...adb, 'shell', 'wm', 'user-rotation']],
    ...['portrait', 'landscape', 'auto'].map(mode => ['/' + mode, ['orient', serial, mode]]),
    ...['back', 'home', 'app_switch'].map(key => ['/' + key, [...adb, 'shell', 'input', 'keyevent', 'KEYCODE_' + key.toUpperCase()]]),
])

async function device(args) {
    const options = { encoding: 'buffer', timeout: 12000, maxBuffer: 20 * 1024 * 1024 }
    const { stdout } = host
        ? await run('ssh', ['-T', '-o', 'BatchMode=yes', '--', host, 'cd ~/Projects/GiliGili && scripts/mobile/dev', ...args], options)
        : await run('scripts/mobile/dev', args, { ...options, cwd: new URL('../../../', import.meta.url) })
    return stdout
}

const pages = new Map([
    ['/', ['index.html', 'text/html']],
    ['/player', ['player.html', 'text/html']],
    ['/tablet.js', ['tablet.js', 'text/javascript']],
    ['/tablet.css', ['tablet.css', 'text/css']],
    ['/mark.svg', ['../../../assets/brand/mark.svg', 'image/svg+xml']],
])

let busy = false
const server = createServer(async (req, res) => {
    res.setHeader('Cache-Control', 'no-store')
    res.setHeader('X-Frame-Options', 'SAMEORIGIN')
    res.setHeader('X-Content-Type-Options', 'nosniff')
    const send = (status, data = '', mime = 'text/plain') => {
        res.writeHead(status, { 'Content-Type': mime + '; charset=utf-8' })
        res.end(data)
    }
    if (req.headers.host !== address) return send(403)
    if (req.method === 'GET') {
        const icon = req.url.match(/^\/icons\/([a-z0-9-]+\.svg)$/)
        const asset = icon ? ['../../../assets/icons/iconoir/' + icon[1], 'image/svg+xml'] : pages.get(req.url)
        if (!asset) return send(404)
        try {
            return send(200, await readFile(new URL(asset[0], import.meta.url)), asset[1])
        } catch {
            return send(404)
        }
    }
    if (req.method !== 'POST' || req.headers.origin !== 'http://' + address) return send(403)
    const args = commands.get(req.url)
    if (!args) return send(404)
    if (busy) return send(409)
    busy = true
    try {
        const output = await device(args)
        if (req.url === '/capture') {
            if (!output.subarray(0, 8).equals(Buffer.from('89504e470d0a1a0a', 'hex'))) return send(502)
            return send(200, output, 'image/png')
        }
        if (req.url === '/open' && !output.includes('Status: ok')) return send(502)
        send(200, req.url === '/rotation' ? output.toString().trim() : '')
    } catch (err) {
        console.error(req.url, err.code, err.signal)
        send(502)
    } finally {
        busy = false
    }
}).listen(18089, '127.0.0.1', () => console.log('http://' + address))

server.on('upgrade', (req, client, head) => {
    const key = req.headers['sec-websocket-key']
    if (req.headers.host !== address || req.headers.origin !== 'http://' + address ||
        req.url !== '/stream' || !/^[\w+/]{22}==$/.test(key)) return client.destroy()
    const target = connect(18088, '127.0.0.1')
    target.on('error', () => client.destroy())
    client.on('error', () => target.destroy())
    client.on('close', () => target.destroy())
    target.on('close', () => client.destroy())
    target.write([
        'GET /?action=proxy-adb&remote=tcp%3A8886&udid=' + serial + ' HTTP/1.1',
        'Host: 127.0.0.1:18088',
        'Origin: http://127.0.0.1:18088',
        'Connection: Upgrade',
        'Upgrade: websocket',
        'Sec-WebSocket-Version: 13',
        'Sec-WebSocket-Key: ' + key, '', ''
    ].join('\r\n'))
    if (head.length) target.write(head)
    client.pipe(target).pipe(client)
})
