import json
import random
import xml.etree.ElementTree as ET
from pathlib import Path


def varint(n):
    b = bytearray()
    while n >= 128:
        b.append((n & 127) | 128)
        n >>= 7
    b.append(n)
    return bytes(b)


def integer(i, n):
    return varint(i * 8) + varint(n)


def field(i, b):
    return varint(i * 8 + 2) + varint(len(b)) + b


def generate(directory=Path(".")):
    rng = random.Random(20261231)
    root = ET.Element("i")
    for key, v in [
        ("chatserver", "offline"),
        ("chatid", 1),
        ("mission", 0),
        ("maxlimit", 10000),
        ("state", 0),
        ("real_name", 0),
        ("source", "k-v"),
    ]:
        ET.SubElement(root, key).text = str(v)
    data = bytearray()
    texts = [
        "这段好流畅",
        "来了来了",
        "再看一遍",
        "颜色真好看",
        "这里的细节好清楚",
        "收藏了",
        "这个镜头我喜欢",
        "这段好精彩",
        "注意看左下角",
        "好快",
        "原来如此",
        "前方高能",
        "时间过得真快",
        "下一段也很好看",
        "画面很清晰",
        "这个转场太自然了",
        "暂停看细节",
        "这是怎么做到的",
        "同步成功",
        "每一帧都很有趣",
    ]
    palette = [0xFFFFFF] * 6 + [0xFFD465, 0x87EDFF, 0xFFABCC, 0x9CFFBC]
    k = 0
    for sec in range(200):
        phase = sec % 20
        if phase < 5:
            batch = [4] * 20 + [5] * 20 + [7] * 10
        else:
            n = 4 if phase % 3 == 0 else 3
            batch = [1] * (50 - n) + [7] * n
        rng.shuffle(batch)
        for j, mode in enumerate(batch):
            idx = sec * 50 + j + 1
            ms = (idx - 1) * 20 + 10
            color = rng.choice(palette)
            text = f"{rng.choice(texts)} {idx:04}"
            if mode == 7:
                y = rng.randint(30, 260)
                kind = k % 4
                x1, x2 = (30, 470) if k % 3 else (470, 30)
                y2 = rng.randint(30, 260)
                alpha = ["1-1", "1-0.25", "0.2-1", "1-0.45"][kind]
                deg = 0 if kind == 0 else rng.choice([12, -15, 22, -24])
                values = [
                    x1,
                    y,
                    alpha,
                    4.0,
                    f"轨迹 {idx:04}",
                    deg,
                    0,
                    x2,
                    y2,
                    3500,
                    100,
                    True,
                    "",
                    kind == 2,
                ]
                if kind == 3:
                    values.append(f"M{x1},{y}L150,60L270,240L380,80L{x2},{y2}")
                text = json.dumps(values, ensure_ascii=False, separators=(",", ":"))
                k += 1
            font = 25 if mode == 7 else 17
            msg = (
                integer(1, idx)
                + integer(2, ms)
                + integer(3, mode)
                + integer(4, font)
                + integer(5, color)
                + field(6, f"{idx:08x}".encode())
                + field(7, text.encode())
                + integer(9, 10)
                + field(12, str(idx).encode())
            )
            data += field(1, msg)
            ET.SubElement(
                root,
                "d",
                p=f"{ms / 1000:.3f},{mode},{font},{color},1700000000,0,{idx:08x},{idx}",
            ).text = text
    assert k == 1000
    ET.indent(root)
    ET.ElementTree(root).write(
        directory / "1080p60.xml", encoding="utf-8", xml_declaration=True
    )
    (directory / "segment.pb").write_bytes(data)


if __name__ == "__main__":
    generate()
