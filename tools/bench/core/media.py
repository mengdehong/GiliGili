import os
import re
import socket
import socketserver
import subprocess
import tempfile
import threading
from contextlib import AbstractContextManager, suppress
from pathlib import Path


def byte_range(value, length):
    match = re.fullmatch(r"bytes=(\+?[0-9]+|)-(\+?[0-9]+|)", value)
    if not match or not length:
        return None
    lo, hi = match.groups()
    try:
        start = int(lo or 0)
        end = int(hi or length - 1)
    except ValueError:
        return None
    if max(start, end) >= 2**64:
        return None
    if not lo:
        return (max(length - end, 0), length - 1) if hi and end else None
    end = min(end, length - 1)
    return (start, end) if start <= end else None


class Handler(socketserver.StreamRequestHandler):
    timeout = 3

    def handle(self):
        try:
            self.transfer()
        except OSError:
            pass

    def transfer(self):
        budget = 16384

        def line():
            nonlocal budget
            data = self.rfile.readline(budget)
            budget -= len(data)
            return data.rstrip(b"\r\n")

        request = line()
        if not re.fullmatch(rb"(GET|HEAD) /video\.mp4 HTTP/1\.[01]", request):
            self.wfile.write(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            return
        value = None
        while header := line():
            key, sep, data = header.partition(b":")
            if sep and key.lower() == b"range":
                value = data.strip().lower().decode("latin1")
        with self.server.video.open("rb") as file:
            length = os.fstat(file.fileno()).st_size
            count = length
            status = "200 OK"
            if value is not None:
                span = byte_range(value, length)
                if span is None:
                    self.wfile.write(
                        f"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".encode()
                    )
                    return
                start, end = span
                file.seek(start)
                count = end - start + 1
                status = f"206 Partial Content\r\nContent-Range: bytes {start}-{end}/{length}"
            self.wfile.write(
                f"HTTP/1.1 {status}\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\nContent-Length: {count}\r\nConnection: close\r\n\r\n".encode()
            )
            if request.startswith(b"GET"):
                while count and (chunk := file.read(min(count, 65536))):
                    self.wfile.write(chunk)
                    count -= len(chunk)


class MediaServer(socketserver.ThreadingTCPServer):
    def __init__(self, path):
        self.video = path
        self.clients = set()
        self.lock = threading.Lock()
        super().__init__(("127.0.0.1", 0), Handler)

    def process_request(self, request, address):
        with self.lock:
            self.clients.add(request)
        super().process_request(request, address)

    def shutdown_request(self, request):
        with self.lock:
            self.clients.discard(request)
        super().shutdown_request(request)

    def server_close(self):
        with self.lock:
            for client in self.clients:
                with suppress(OSError):
                    client.shutdown(socket.SHUT_RDWR)
        super().server_close()


class Video(AbstractContextManager):
    def __init__(self, path):
        self.server = MediaServer(path)
        self.port = self.server.server_address[1]
        self.url = f"http://127.0.0.1:{self.port}/video.mp4"
        self.worker = threading.Thread(
            target=self.server.serve_forever, args=(0.05,), daemon=True
        )
        self.worker.start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.worker.join()

    def __exit__(self, *args):
        self.close()


def serve(directory, size):
    video = Path(directory) / f"{size}.mp4"
    if not video.exists() or not video.stat().st_size:
        with tempfile.TemporaryDirectory(dir=directory) as tmp:
            clip = Path(tmp) / "clip.mp4"
            output = Path(tmp) / "video.mp4"
            ffmpeg = ["ffmpeg", "-nostdin", "-loglevel", "error"]
            try:
                result = subprocess.run(
                    [
                        *ffmpeg,
                        "-f",
                        "lavfi",
                        "-i",
                        f"testsrc2=size={size}:rate=30",
                        "-t",
                        "2",
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-threads",
                        "4",
                        "-g",
                        "60",
                        clip,
                    ],
                    check=False,
                )
            except OSError as e:
                raise RuntimeError("请安装 ffmpeg") from e
            if result.returncode:
                raise RuntimeError(f"无法编码 {size} 测试片段")
            if subprocess.run(
                [
                    *ffmpeg,
                    "-stream_loop",
                    "14",
                    "-i",
                    clip,
                    "-f",
                    "lavfi",
                    "-i",
                    "anullsrc=r=48000:cl=stereo",
                    "-t",
                    "30",
                    "-c:v",
                    "copy",
                    "-c:a",
                    "aac",
                    "-movflags",
                    "+faststart",
                    output,
                ],
                check=False,
            ).returncode:
                raise RuntimeError(f"无法生成 {size} 测试视频")
            output.replace(video)
    return Video(video)
