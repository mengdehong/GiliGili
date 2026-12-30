#!/usr/bin/env node
import { createHash } from "node:crypto";
import { createReadStream, existsSync, statSync } from "node:fs";
import { readFile } from "node:fs/promises";
import http from "node:http";
import path from "node:path";
import { Readable } from "node:stream";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function parseArgs(argv) {
  const out = {
    host: process.env.HOST || "127.0.0.1",
    port: Number(process.env.PORT || 8787),
    distDir: path.resolve(__dirname, process.env.NSH_DIST_DIR || "dist"),
    demoMediaDir: path.resolve(__dirname, process.env.DEMO_MEDIA_DIR || "../../../website/media"),
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--port" && argv[i + 1]) {
      out.port = Number(argv[i + 1]);
      i += 1;
    } else if (arg === "--host" && argv[i + 1]) {
      out.host = argv[i + 1];
      i += 1;
    } else if (arg === "--dist" && argv[i + 1]) {
      out.distDir = path.resolve(argv[i + 1]);
      i += 1;
    } else if (arg === "--demo-media" && argv[i + 1]) {
      out.demoMediaDir = path.resolve(argv[i + 1]);
      i += 1;
    }
  }
  return out;
}

const BILI_USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const TARGET_ORIGINS = {
  api: "https://api.bilibili.com",
  passport: "https://passport.bilibili.com",
  live: "https://api.live.bilibili.com",
  search: "https://s.search.bilibili.com",
  vc: "https://api.vc.bilibili.com",
  www: "https://www.bilibili.com",
};

const ALLOWED_SHORTLINK_HOSTS = new Set(["b23.tv", "bili2233.cn"]);

const ALLOWED_MEDIA_SUFFIXES = [
  ".hdslb.com",
  ".biliimg.com",
  ".bilivideo.com",
  ".bilivideo.cn",
  ".akamaized.net",
];

const MIXIN_KEY_ENC_TAB = [
  46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35,
  27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39, 12, 38, 41, 13,
  37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4,
  22, 25, 54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

let cachedWbi = {
  mixinKey: "",
  expiresAt: 0,
};

function extractKeyStem(url) {
  const str = String(url || "");
  const slash = str.lastIndexOf("/");
  const file = slash >= 0 ? str.slice(slash + 1) : str;
  const dot = file.indexOf(".");
  return dot >= 0 ? file.slice(0, dot) : file;
}

function computeMixinKey(raw) {
  let out = "";
  for (let i = 0; i < 32; i += 1) {
    const idx = MIXIN_KEY_ENC_TAB[i];
    if (idx < raw.length) {
      out += raw[idx];
    }
  }
  return out;
}

async function getWbiMixinKey(cookieHeader) {
  const now = Date.now();
  if (cachedWbi.mixinKey && now < cachedWbi.expiresAt) {
    return cachedWbi.mixinKey;
  }
  const headers = {
    "User-Agent": BILI_USER_AGENT,
    Referer: "https://www.bilibili.com/",
    Origin: "https://www.bilibili.com",
    Accept: "application/json",
  };
  if (cookieHeader) {
    headers.Cookie = cookieHeader;
  }
  const res = await fetch("https://api.bilibili.com/x/web-interface/nav", { headers });
  const json = await res.json();
  const wbiImg = json?.data?.wbi_img;
  const imgKey = extractKeyStem(wbiImg?.img_url);
  const subKey = extractKeyStem(wbiImg?.sub_url);
  if (imgKey && subKey) {
    const mixinKey = computeMixinKey(imgKey + subKey);
    cachedWbi = {
      mixinKey,
      expiresAt: now + 30 * 60 * 1000,
    };
    return mixinKey;
  }
  throw new Error("未能获取 WBI 签名密钥");
}

function signWbiPath(pathAndQuery, mixinKey) {
  const parsed = new URL(pathAndQuery, "https://api.bilibili.com");
  const entries = [];
  for (const [k, v] of parsed.searchParams.entries()) {
    if (k !== "w_rid" && k !== "wts") {
      entries.push([k, String(v).replace(/[!'()*]/g, "")]);
    }
  }
  const wts = String(Math.floor(Date.now() / 1000));
  entries.push(["wts", wts]);
  entries.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
  const query = entries
    .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
    .join("&");
  const wRid = createHash("md5").update(query + mixinKey).digest("hex");
  return `${parsed.pathname}?${query}&w_rid=${wRid}`;
}

function mimeForExt(filePath) {
  const ext = path.extname(filePath).toLowerCase();
  switch (ext) {
    case ".html":
      return "text/html; charset=utf-8";
    case ".js":
    case ".mjs":
      return "text/javascript; charset=utf-8";
    case ".css":
      return "text/css; charset=utf-8";
    case ".wasm":
      return "application/wasm";
    case ".json":
      return "application/json; charset=utf-8";
    case ".webp":
      return "image/webp";
    case ".png":
      return "image/png";
    case ".jpg":
    case ".jpeg":
      return "image/jpeg";
    case ".svg":
      return "image/svg+xml";
    case ".mp4":
      return "video/mp4";
    default:
      return "application/octet-stream";
  }
}

function safeResolveUnder(baseDir, relPath) {
  const decoded = decodeURIComponent(relPath).replace(/^\/+/, "");
  if (decoded.includes("\0")) return null;
  const resolved = path.resolve(baseDir, decoded);
  const normalizedBase = path.resolve(baseDir);
  if (resolved !== normalizedBase && !resolved.startsWith(normalizedBase + path.sep)) {
    return null;
  }
  return resolved;
}

function serveFileWithRange(req, res, filePath) {
  if (!existsSync(filePath)) {
    res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Not Found");
    return;
  }
  const st = statSync(filePath);
  if (!st.isFile()) {
    res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Not Found");
    return;
  }

  const total = st.size;
  const contentType = mimeForExt(filePath);
  const rangeHeader = req.headers.range;

  if (rangeHeader && rangeHeader.startsWith("bytes=")) {
    const [startStr, endStr] = rangeHeader.slice(6).split("-");
    let start = startStr ? Number.parseInt(startStr, 10) : 0;
    let end = endStr ? Number.parseInt(endStr, 10) : total - 1;
    if (!startStr && endStr) {
      const suffix = Number.parseInt(endStr, 10);
      start = Math.max(0, total - suffix);
      end = total - 1;
    }
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 0 || start >= total || end < start) {
      res.writeHead(416, {
        "Content-Range": `bytes */${total}`,
        "Accept-Ranges": "bytes",
      });
      res.end();
      return;
    }
    end = Math.min(end, total - 1);
    const chunkLen = end - start + 1;
    res.writeHead(206, {
      "Content-Type": contentType,
      "Content-Length": String(chunkLen),
      "Content-Range": `bytes ${start}-${end}/${total}`,
      "Accept-Ranges": "bytes",
      "Cache-Control": "no-cache",
    });
    if (req.method === "HEAD") {
      res.end();
      return;
    }
    createReadStream(filePath, { start, end }).pipe(res);
    return;
  }

  res.writeHead(200, {
    "Content-Type": contentType,
    "Content-Length": String(total),
    "Accept-Ranges": "bytes",
    "Cache-Control": "no-cache",
  });
  if (req.method === "HEAD") {
    res.end();
    return;
  }
  createReadStream(filePath).pipe(res);
}

function decodeXmlEntities(str) {
  return str
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&amp;/g, "&");
}

function convertDanmakuXmlToJson(xml) {
  const items = [];
  const re = /<d\s+p="([^"]+)">([\s\S]*?)<\/d>/g;
  let match = re.exec(xml);
  while (match) {
    const parts = match[1].split(",");
    if (parts.length >= 8) {
      items.push({
        time: Number.parseFloat(parts[0]) || 0,
        mode: Number.parseInt(parts[1], 10) || 1,
        size: Number.parseInt(parts[2], 10) || 25,
        color: Number.parseInt(parts[3], 10) || 0xffffff,
        sentAt: Number.parseInt(parts[4], 10) || 0,
        pool: Number.parseInt(parts[5], 10) || 0,
        senderHash: parts[6] || "",
        id: parts[7] || "0",
        text: decodeXmlEntities(match[2]),
      });
    }
    match = re.exec(xml);
  }
  return JSON.stringify({ code: 0, message: "0", data: items });
}

function extractSetCookiePairs(headers) {
  const rawList = typeof headers.getSetCookie === "function" ? headers.getSetCookie() : [];
  const pairs = [];
  for (const line of rawList) {
    const first = String(line).split(";")[0]?.trim();
    if (first && first.includes("=")) {
      pairs.push(first);
    }
  }
  return pairs.length > 0 ? pairs.join("; ") : undefined;
}

async function readRequestBody(req, maxBytes = 2 * 1024 * 1024) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > maxBytes) {
      throw new Error("请求体超出大小限制");
    }
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

function isAllowedMediaHost(host) {
  const h = String(host || "").toLowerCase();
  if (!h || h.includes("/") || h.includes(":")) return false;
  return ALLOWED_MEDIA_SUFFIXES.some((suffix) => h.endsWith(suffix));
}

function setCorsHeaders(res) {
  res.setHeader("Access-Control-Allow-Origin", "*");
  res.setHeader("Access-Control-Allow-Methods", "GET, HEAD, POST, OPTIONS");
  res.setHeader("Access-Control-Allow-Headers", "Content-Type, Range, X-Bili-Cookie");
  res.setHeader("Access-Control-Expose-Headers", "Content-Length, Content-Range, Accept-Ranges");
}

function safeReferer(raw) {
  if (typeof raw !== "string" || !raw.trim()) {
    return "https://www.bilibili.com/";
  }
  try {
    const parsed = new URL(raw);
    const host = parsed.hostname.toLowerCase();
    if (
      parsed.protocol === "https:" &&
      (host === "bilibili.com" || host.endsWith(".bilibili.com"))
    ) {
      return parsed.href;
    }
  } catch {}
  return "https://www.bilibili.com/";
}

async function handleBiliProxyPost(req, res) {
  try {
    const rawBody = await readRequestBody(req);
    const payload = JSON.parse(rawBody.toString("utf8"));
    const targetKey = String(payload.target || "api");
    const method = String(payload.method || "GET").toUpperCase();
    let reqPath = String(payload.path || "/");
    if (!reqPath.startsWith("/")) reqPath = `/${reqPath}`;
    const cookieHeader = String(payload.cookie || "").trim();
    const referer = safeReferer(payload.referer);

    let upstreamUrl = "";
    if (targetKey === "subtitle" || targetKey === "media") {
      const rest = reqPath.replace(/^\/+/, "");
      const slash = rest.indexOf("/");
      if (slash <= 0) {
        res.writeHead(400, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 400, body: "", error: "无效的媒体资源路径" }));
        return;
      }
      const host = rest.slice(0, slash);
      const subPath = rest.slice(slash);
      if (!isAllowedMediaHost(host)) {
        res.writeHead(403, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 403, body: "", error: "不允许的资源域名" }));
        return;
      }
      upstreamUrl = `https://${host}${subPath}`;
    } else if (targetKey === "shortlink") {
      const rest = reqPath.replace(/^\/+/, "");
      const slash = rest.indexOf("/");
      if (slash <= 0) {
        res.writeHead(400, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 400, body: "", error: "无效的短链路径" }));
        return;
      }
      const host = rest.slice(0, slash).toLowerCase();
      const subPath = rest.slice(slash);
      if (!ALLOWED_SHORTLINK_HOSTS.has(host)) {
        res.writeHead(403, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 403, body: "", error: "不支持的短链域名" }));
        return;
      }
      const shortRes = await fetch(`https://${host}${subPath}`, {
        method: "GET",
        headers: { "User-Agent": BILI_USER_AGENT },
        redirect: "follow",
      });
      res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
      res.end(
        JSON.stringify({
          ok: true,
          status: shortRes.status,
          body: JSON.stringify({ code: 0, message: "0", data: { url: shortRes.url } }),
        }),
      );
      return;
    } else {
      const origin = TARGET_ORIGINS[targetKey];
      if (!origin) {
        res.writeHead(400, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 400, body: "", error: "不支持的目标域名" }));
        return;
      }
      if (payload.wbi) {
        const mixinKey = await getWbiMixinKey(cookieHeader);
        reqPath = signWbiPath(reqPath, mixinKey);
      }
      upstreamUrl = new URL(reqPath, origin).href;
    }

    const wantsXmlJson =
      targetKey === "api" &&
      reqPath.startsWith("/x/v1/dm/list.so") &&
      reqPath.includes("format=json");

    const headers = {
      "User-Agent": BILI_USER_AGENT,
      Referer: referer,
      Origin: "https://www.bilibili.com",
      Accept: payload.binary ? "*/*" : "application/json, text/plain",
    };
    if (cookieHeader) {
      headers.Cookie = cookieHeader;
    }

    const fetchInit = {
      method,
      headers,
      redirect: "follow",
    };
    if (method === "POST" && payload.body != null) {
      headers["Content-Type"] =
        payload.contentType === "json"
          ? "application/json; charset=UTF-8"
          : "application/x-www-form-urlencoded; charset=UTF-8";
      fetchInit.body = String(payload.body);
    }

    const upstreamRes = await fetch(upstreamUrl, fetchInit);
    const setCookie = extractSetCookiePairs(upstreamRes.headers);

    if (payload.binary) {
      const buf = Buffer.from(await upstreamRes.arrayBuffer());
      if (buf.byteLength > 12 * 1024 * 1024) {
        res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
        res.end(JSON.stringify({ ok: false, status: 413, body: "", error: "资源体积超出代理限制" }));
        return;
      }
      res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
      res.end(
        JSON.stringify({
          ok: upstreamRes.status >= 200 && upstreamRes.status < 400,
          status: upstreamRes.status,
          body: buf.toString("base64"),
          set_cookie: setCookie,
        }),
      );
      return;
    }

    const text = await upstreamRes.text();
    const finalBody = wantsXmlJson && text.trimStart().startsWith("<")
      ? convertDanmakuXmlToJson(text)
      : text;

    res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
    res.end(
      JSON.stringify({
        ok: upstreamRes.status >= 200 && upstreamRes.status < 500,
        status: upstreamRes.status,
        body: finalBody,
        set_cookie: setCookie,
      }),
    );
  } catch (err) {
    res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
    res.end(
      JSON.stringify({
        ok: false,
        status: 502,
        body: "",
        error: String(err?.message ?? err),
      }),
    );
  }
}

async function handleDirectBiliApi(req, res, pathname, search) {
  const rest = pathname.slice("/bili-api/".length);
  const slash = rest.indexOf("/");
  const targetKey = slash >= 0 ? rest.slice(0, slash) : "api";
  const subPath = slash >= 0 ? rest.slice(slash) : "/";
  const origin = TARGET_ORIGINS[targetKey] || TARGET_ORIGINS.api;
  const forwardPath = TARGET_ORIGINS[targetKey] ? subPath : `/${rest}`;
  const upstreamUrl = new URL(forwardPath + search, origin).href;

  const headers = {
    "User-Agent": BILI_USER_AGENT,
    Referer: "https://www.bilibili.com/",
    Origin: "https://www.bilibili.com",
    Accept: req.headers.accept || "application/json",
  };
  const cookie = req.headers["x-bili-cookie"] || req.headers.cookie;
  if (cookie) {
    headers.Cookie = Array.isArray(cookie) ? cookie.join("; ") : cookie;
  }
  const init = {
    method: req.method,
    headers,
    redirect: "follow",
  };
  if (req.method === "POST") {
    const bodyBuf = await readRequestBody(req);
    headers["Content-Type"] =
      req.headers["content-type"] || "application/x-www-form-urlencoded; charset=UTF-8";
    init.body = bodyBuf;
  }
  const upstreamRes = await fetch(upstreamUrl, init);
  const respBuf = Buffer.from(await upstreamRes.arrayBuffer());
  const outHeaders = {
    "Content-Type": upstreamRes.headers.get("content-type") || "application/json; charset=utf-8",
    "Content-Length": String(respBuf.length),
  };
  const setCookie = extractSetCookiePairs(upstreamRes.headers);
  if (setCookie) {
    outHeaders["X-Bili-Set-Cookie"] = setCookie;
  }
  res.writeHead(upstreamRes.status, outHeaders);
  res.end(respBuf);
}

async function handleBiliMediaProxy(req, res, pathname, search) {
  const rest = pathname.slice("/bili-media/".length);
  const slash = rest.indexOf("/");
  if (slash <= 0) {
    res.writeHead(400, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Invalid media path");
    return;
  }
  const host = rest.slice(0, slash);
  const mediaPath = rest.slice(slash);
  if (!isAllowedMediaHost(host)) {
    res.writeHead(403, { "Content-Type": "text/plain; charset=utf-8" });
    res.end("Forbidden upstream media host");
    return;
  }
  const upstreamUrl = `https://${host}${mediaPath}${search}`;
  const headers = {
    "User-Agent": BILI_USER_AGENT,
    Referer: "https://www.bilibili.com/",
    Origin: "https://www.bilibili.com",
  };
  if (req.headers.range) {
    headers.Range = req.headers.range;
  }

  const upstreamRes = await fetch(upstreamUrl, {
    method: req.method === "HEAD" ? "HEAD" : "GET",
    headers,
    redirect: "follow",
  });

  const outHeaders = {
    "Content-Type": upstreamRes.headers.get("content-type") || "application/octet-stream",
    "Cache-Control": "public, max-age=300",
  };
  for (const key of ["content-length", "content-range", "accept-ranges"]) {
    const val = upstreamRes.headers.get(key);
    if (val) outHeaders[key] = val;
  }

  res.writeHead(upstreamRes.status, outHeaders);
  if (req.method === "HEAD" || !upstreamRes.body) {
    res.end();
    return;
  }
  Readable.fromWeb(upstreamRes.body).pipe(res);
}

export function createCompanionServer(config) {
  return http.createServer(async (req, res) => {
    setCorsHeaders(res);
    if (req.method === "OPTIONS") {
      res.writeHead(204);
      res.end();
      return;
    }

    const parsed = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);
    const { pathname, search } = parsed;

    try {
      if (pathname === "/healthz") {
        const body = await readFile(path.join(config.distDir, "giligili-nsh.wasm"))
          .then((b) => JSON.stringify({ ok: true, wasmBytes: b.byteLength }))
          .catch(() => JSON.stringify({ ok: true, wasmBytes: 0 }));
        res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
        res.end(body);
        return;
      }

      if (pathname === "/bili-api/proxy" && req.method === "POST") {
        await handleBiliProxyPost(req, res);
        return;
      }

      if (pathname.startsWith("/bili-api/")) {
        await handleDirectBiliApi(req, res, pathname, search);
        return;
      }

      if (pathname.startsWith("/bili-media/")) {
        await handleBiliMediaProxy(req, res, pathname, search);
        return;
      }

      if (pathname.startsWith("/demo-media/")) {
        const rel = pathname.slice("/demo-media/".length);
        const target = safeResolveUnder(config.demoMediaDir, rel);
        if (!target) {
          res.writeHead(403);
          res.end("Forbidden");
          return;
        }
        serveFileWithRange(req, res, target);
        return;
      }

      const relStatic = pathname === "/" ? "index.html" : pathname;
      const staticTarget = safeResolveUnder(config.distDir, relStatic);
      if (!staticTarget) {
        res.writeHead(403);
        res.end("Forbidden");
        return;
      }
      serveFileWithRange(req, res, staticTarget);
    } catch (err) {
      if (!res.headersSent) {
        res.writeHead(500, { "Content-Type": "text/plain; charset=utf-8" });
      }
      res.end(String(err?.message ?? err));
    }
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const cfg = parseArgs(process.argv.slice(2));
  const server = createCompanionServer(cfg);
  server.listen(cfg.port, cfg.host, () => {
    console.log(`GiliGili NSH Web server listening on http://${cfg.host}:${cfg.port}`);
  });
}
