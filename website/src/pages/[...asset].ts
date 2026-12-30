import type { APIRoute } from 'astro';
import { readFile } from 'node:fs/promises';
import sharp from 'sharp';

function contentTypeFor(asset: string) {
  if (asset.endsWith('.png')) return 'image/png';
  if (asset.endsWith('.svg')) return 'image/svg+xml';
  if (asset.endsWith('.webp')) return 'image/webp';
  if (asset.endsWith('.mp4')) return 'video/mp4';
  if (asset.endsWith('.json')) return 'application/json; charset=utf-8';
  return 'application/octet-stream';
}

export function getStaticPaths() {
  const remoteDemo = Boolean((import.meta.env.PUBLIC_DEMO_BASE || '').trim());
  const coverIndices = Array.from({ length: 16 }, (_, index) => index);
  const demoMediaPaths = remoteDemo
    ? []
    : [
        ...coverIndices.map((index) => ({
          params: { asset: `demo-media/covers/${index}.webp` },
          props: { source: `./media/covers/${index}.webp` },
        })),
        { params: { asset: 'demo-media/covers.json' }, props: { source: './media/covers.json' } },
        { params: { asset: 'demo-media/orbit/earth.mp4' }, props: { source: './media/orbit/earth.mp4' } },
        { params: { asset: 'demo-media/orbit/earth.json' }, props: { source: './media/orbit/earth.json' } },
      ];
  return [
    { params: { asset: 'assets/logo.svg' }, props: { source: '../assets/brand/logo.svg' } },
    { params: { asset: 'assets/terminal-commands.webp' }, props: { source: '../docs/screenshot/terminal-commands.webp' } },
    { params: { asset: 'assets/overview.webp' }, props: { source: '../docs/screenshot/overview.webp' } },
    ...['home', 'video-player', 'theater-mode', 'settings'].flatMap((name) => {
      const props = { source: `../docs/screenshot/${name}.webp` };
      return [
        { params: { asset: `assets/${name}.webp` }, props },
        { params: { asset: `screenshots/${name}.png` }, props },
      ];
    }),
    ...demoMediaPaths,
  ];
}

export const GET: APIRoute = async ({ params, props, request }) => {
  const asset = params.asset!;
  const png = asset.endsWith('.png');
  const data = png ? await sharp(props.source).png().toBuffer() : await readFile(props.source);
  const contentType = contentTypeFor(asset);
  const range = import.meta.env.DEV && asset.endsWith('.mp4') ? request.headers.get('range') : null;

  if (range && asset.endsWith('.mp4')) {
    const total = data.byteLength;
    const match = /^bytes=(\d*)-(\d*)$/.exec(range.trim());
    if (match) {
      const start = match[1] ? Number.parseInt(match[1], 10) : 0;
      const end = match[2] ? Math.min(Number.parseInt(match[2], 10), total - 1) : total - 1;
      if (start >= 0 && start <= end && start < total) {
        const chunk = data.subarray(start, end + 1);
        return new Response(new Uint8Array(chunk), {
          status: 206,
          headers: {
            'Content-Type': contentType,
            'Accept-Ranges': 'bytes',
            'Content-Range': `bytes ${start}-${end}/${total}`,
            'Content-Length': String(chunk.byteLength),
          },
        });
      }
    }
  }

  const headers: Record<string, string> = { 'Content-Type': contentType };
  if (asset.endsWith('.mp4')) {
    headers['Accept-Ranges'] = 'bytes';
  }
  return new Response(new Uint8Array(data), { headers });
};
