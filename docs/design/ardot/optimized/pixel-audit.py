# 优化稿像素对齐体检脚本（输入为 2x PNG；输出为 1x 逻辑 pt）
# 用法：python docs/design/ardot/optimized/pixel-audit.py
from PIL import Image
import numpy as np
from collections import deque
import os

BASE = os.path.dirname(os.path.abspath(__file__))
LIGHT = {"bg": "#F2F2F7", "card": "#FFFFFF", "border": "#D1D1D6", "secondary": "#E5E5EA", "accent": "#E9E9EE", "primary": "#0071EC", "signal": "#1B7F37", "fg": "#000000", "muted": "#636366"}
DARK = {"bg": "#000000", "card": "#1C1C1E", "border": "#38383A", "secondary": "#2C2C2E", "accent": "#2C2C2E", "primary": "#0974DF", "signal": "#4CD964", "fg": "#FFFFFF", "muted": "#AEAEB2"}

def load(name):
    return np.array(Image.open(os.path.join(BASE, name)).convert("RGB"))

def rgb(hexcolor):
    h = hexcolor.lstrip("#")
    return np.array([int(h[i:i+2], 16) for i in (0, 2, 4)], dtype=np.uint8)

def components(arr, hexcolor, min_area=80):
    mask = np.all(arr == rgb(hexcolor), axis=-1)
    visited = np.zeros_like(mask, dtype=bool)
    ys, xs = np.where(mask)
    out = []
    for y0, x0 in zip(ys, xs):
        if visited[y0, x0]:
            continue
        q = deque([(y0, x0)])
        visited[y0, x0] = True
        minx = maxx = x0
        miny = maxy = y0
        count = 0
        while q:
            y, x = q.popleft()
            count += 1
            if x < minx: minx = x
            if x > maxx: maxx = x
            if y < miny: miny = y
            if y > maxy: maxy = y
            for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                ny, nx = y + dy, x + dx
                if 0 <= ny < mask.shape[0] and 0 <= nx < mask.shape[1] and mask[ny, nx] and not visited[ny, nx]:
                    visited[ny, nx] = True
                    q.append((ny, nx))
        if count >= min_area:
            out.append({"x0": minx/2, "y0": miny/2, "x1": (maxx+1)/2, "y1": (maxy+1)/2, "w": (maxx-minx+1)/2, "h": (maxy-miny+1)/2})
    return out

def fmt(cs):
    return "; ".join(f"[{c['x0']:.1f}..{c['x1']:.1f}, y {c['y0']:.1f}..{c['y1']:.1f}, {c['w']:.1f}x{c['h']:.1f}]" for c in cs)

ANDROID = [
    ("A-O1", "android/A-O1_receive-light-unconnected-hosts_412x915.png", LIGHT),
    ("A-O2", "android/A-O2_receive-dark-unconnected-empty_412x915.png", DARK),
    ("A-O3", "android/A-O3_receive-dark-receiving_412x915.png", DARK),
    ("A-O4", "android/A-O4_receive-light-details-full.png", LIGHT),
    ("A-O5", "android/A-O5_send-light-order_412x915.png", LIGHT),
    ("A-O6", "android/A-O6_send-dark-permission-error_412x915.png", DARK),
    ("A-O7", "android/A-O7_send-light-active-summary_412x915.png", LIGHT),
    ("A-O8", "android/A-O8_settings-dark-receiving-strip_412x915.png", DARK),
    ("A-O9", "android/A-O9_receive-light-connect-failed_412x915.png", LIGHT),
    ("A-O10", "android/A-O10_receive-light-first-use-empty_412x915.png", LIGHT),
    ("A-O11", "android/A-O11_manual-connect-light_412x915.png", LIGHT),
    ("A-O12", "android/A-O12_manual-connect-dark_412x915.png", DARK),
    ("A-O13", "android/A-O13_clear-history-light_412x915.png", LIGHT),
    ("A-O14", "android/A-O14_receive-light-four-peers_412x915.png", LIGHT),
    ("A-O15", "android/A-O15_receive-dark-partial-failure_412x915.png", DARK),
    ("A-O16", "android/A-O16_settings-device-name-light_412x915.png", LIGHT),
    ("A-O17", "android/A-O17_settings-device-name-dark_412x915.png", DARK),
]
PC = [
    ("PC-O1", "pc/PC-O1_broadcast-light-first-start_1100x720.png", LIGHT),
    ("PC-O2", "pc/PC-O2_broadcast-light-waiting_1100x720.png", LIGHT),
    ("PC-O3", "pc/PC-O3_broadcast-dark-active_1100x720.png", DARK),
    ("PC-O4", "pc/PC-O4_broadcast-light-paused_1100x720.png", LIGHT),
    ("PC-O5", "pc/PC-O5_connection-details-dark_1100x920.png", DARK),
    ("PC-O6", "pc/PC-O6_settings-light_1100x1100.png", LIGHT),
    ("PC-O7", "pc/PC-O7_broadcast-dark-error_1100x720.png", DARK),
    ("PC-O8", "pc/PC-O8_receive-light-unconnected_1100x720.png", LIGHT),
    ("PC-O9", "pc/PC-O9_settings-device-name_1100x1100.png", LIGHT),
]

print("== A. Android page-level full-width controls (expect x 20..392) ==")
for tag, fn, th in ANDROID:
    arr = load(fn)
    prim = [c for c in components(arr, th["primary"], 1000) if c["w"] >= 350 and c["h"] >= 40]
    sec = [c for c in components(arr, th["secondary"], 1000) if c["w"] >= 350 and c["h"] >= 40]
    print(f"{tag}: primary {fmt(prim) or '-'} | secondary(full) {fmt(sec) or '-'}")

print("\n== B. Android cards (expect x 20..392) ==")
for tag, fn, th in ANDROID:
    arr = load(fn)
    cards = [c for c in components(arr, th["card"], 3000) if c["w"] >= 350 and c["h"] >= 20]
    # 排除被文字/子节点打断后产生的小块：仅显示宽度>=350且高度>=30、按 y 排序的前若干
    cards = sorted([c for c in cards if c["h"] >= 30], key=lambda c: c["y0"])
    print(f"{tag}: {fmt(cards[:8]) or '-'}")

print("\n== C. Android in-card controls (w 90..345, h 44..50) ==")
for tag, fn, th in ANDROID:
    arr = load(fn)
    comps = [c for c in components(arr, th["secondary"], 400) if 90 <= c["w"] <= 345 and 40 <= c["h"] <= 52]
    comps = sorted(comps, key=lambda c: (c["y0"], c["x0"]))
    print(f"{tag}: {fmt(comps[:12]) or '-'}")

print("\n== D. PC main cards width 800 (expect x 268..1068) / sidebar card (12..223) ==")
for tag, fn, th in PC:
    arr = load(fn)
    cards = [c for c in components(arr, th["card"], 4000) if c["w"] >= 700 and c["h"] >= 30]
    cards = sorted(cards, key=lambda c: c["y0"])
    side = [c for c in components(arr, th["card"], 1500) if 200 <= c["w"] <= 220 and 20 <= c["h"] <= 160]
    print(f"{tag}: main {fmt(cards[:8]) or '-'} | sidebar {fmt(side) or '-'}")

print("\n== E. PC-O5 jitter + info + PC-O6 switch + PC-O1/O2 guide ==")
arr = load("pc/PC-O5_connection-details-dark_1100x920.png")
sec = [c for c in components(arr, "#2C2C2E") if 350 <= c["w"] <= 400 and 35 <= c["h"] <= 60 and 450 < c["y0"] < 600]
lines = [c for c in components(arr, "#0974DF", 100) if 0.5 <= c["h"] <= 3 and c["w"] > 300 and 450 < c["y0"] < 600]
print("PC-O5 jitter secondary:", fmt(sec))
print("PC-O5 jitter selected stroke:", fmt(lines))
arr = load("pc/PC-O6_settings-light_1100x1100.png")
sw = [c for c in components(arr, "#0071EC", 100) if 280 <= c["y0"] <= 380 and 35 <= c["w"] <= 50 and c["h"] <= 30]
print("PC-O6 switch track:", fmt(sw))
for fn in ["pc/PC-O1_broadcast-light-first-start_1100x720.png"]:
    arr = load(fn)
    bg = [c for c in components(arr, "#EDEDF2", 1000) if c["w"] > 600 and c["y0"] < 400][0]
    sub = arr[int(bg["y0"]*2)+2:int(bg["y1"]*2)-2, int(bg["x0"]*2):int(bg["x1"]*2)]
    xs = np.where(np.all(sub == rgb("#636366"), axis=-1))[1]
    print(f"{fn.split('/')[-1]} guide bbox x {bg['x0']:.1f}..{bg['x1']:.1f}; text min x = {bg['x0'] + xs.min()/2:.1f}")
# PC-O2 文案精简后已移除引导条（无 #EDEDF2 块），不再做该像素检查

print("\n== F. A-O7 jitter + A-O8 状态条 + A-O4 2x2 网格 ==")
for tag, fn, sec_c, pri_c in [
    ("A-O7", "android/A-O7_send-light-active-summary_412x915.png", "#E5E5EA", "#0071EC"),
]:
    arr = load(fn)
    sec = [c for c in components(arr, sec_c) if 170 <= c["w"] <= 190 and 40 <= c["h"] <= 52 and 540 <= c["y0"] <= 640]
    lines = [c for c in components(arr, pri_c, 100) if 0.5 <= c["h"] <= 3 and 120 <= c["w"] <= 190 and 540 <= c["y0"] <= 640]
    print(f"{tag} jitter secondary {fmt(sec)} | stroke {fmt(lines)}")
arr = load("android/A-O8_settings-dark-receiving-strip_412x915.png")
btn = [c for c in components(arr, "#2C2C2E") if c["y0"] > 760 and c["w"] > 40]
dotc = [c for c in components(arr, "#4CD964", 20) if c["y0"] > 760]
strip = arr[1564:1692, 0:824]
fg = np.all(strip == rgb("#FFFFFF"), axis=-1)
ys, xs = np.where(fg)
text_y0 = (ys.min() + 1564) / 2
text_y1 = (ys.max() + 1564 + 1) / 2
print(f"A-O8 view button {fmt(btn)} | dot {fmt(dotc[:1])} | white text y {text_y0:.1f}..{text_y1:.1f} center {(text_y0+text_y1)/2:.1f} (strip center 814)")
ok = (len(btn) == 1 and abs(btn[0]["x0"] - 328) <= 0.5 and abs(btn[0]["x1"] - 392) <= 0.5
      and abs(btn[0]["w"] - 64) <= 0.5 and abs(btn[0]["h"] - 48) <= 0.5 and abs((text_y0 + text_y1) / 2 - 814) <= 1.0)
print(f"[{'PASS' if ok else 'FAIL'}] A-O8 状态条「查看」64x48 right=392 且文字垂直居中")
arr = load("android/A-O4_receive-light-details-full.png")
borders = components(arr, "#D1D1D6", 100)
grid = [c for c in borders if c["w"] > 300 and c["h"] > 100][0]
gy0, gy1 = int(grid["y0"]*2)+2, int(grid["y1"]*2)-2
cols = np.all(arr[gy0:gy1] == rgb("#D1D1D6"), axis=-1).sum(axis=0)
peaks = [i for i in range(len(cols)) if cols[i] > (gy1-gy0)*0.5]
inner = [c for c in borders if 330 <= c["w"] <= 350 and c["h"] <= 3]
center = (peaks[0] + peaks[-1]) / 4 if peaks else -1
print(f"A-O4 grid {fmt([grid])} | divider px {peaks} center {center:.2f} | inset dividers {fmt(inner[:6])}")
ok = (abs(grid["x0"] - 36) <= 0.5 and abs(grid["x1"] - 376) <= 0.5 and abs(grid["w"] - 340) <= 0.5
      and abs(grid["h"] - 149) <= 0.5 and abs(center - 206) <= 1.0)
print(f"[{'PASS' if ok else 'FAIL'}] A-O4 内嵌 2x2 网格 x36..376 宽 340、分栏居中 206")

print("\n== G. Android 头部 + / 刷新 / 行尾 chevron / 弹窗（2026-12-24） ==")
for tag, fn, th in [
    ("A-O1", "android/A-O1_receive-light-unconnected-hosts_412x915.png", LIGHT),
    ("A-O2", "android/A-O2_receive-dark-unconnected-empty_412x915.png", DARK),
    ("A-O9", "android/A-O9_receive-light-connect-failed_412x915.png", LIGHT),
    ("A-O10", "android/A-O10_receive-light-first-use-empty_412x915.png", LIGHT),
    ("A-O3", "android/A-O3_receive-dark-receiving_412x915.png", DARK),
    ("A-O4", "android/A-O4_receive-light-details-full.png", LIGHT),
    ("A-O14", "android/A-O14_receive-light-four-peers_412x915.png", LIGHT),
    ("A-O15", "android/A-O15_receive-dark-partial-failure_412x915.png", DARK),
    ("A-O5", "android/A-O5_send-light-order_412x915.png", LIGHT),
    ("A-O6", "android/A-O6_send-dark-permission-error_412x915.png", DARK),
    ("A-O7", "android/A-O7_send-light-active-summary_412x915.png", LIGHT),
]:
    arr = load(fn)
    plus = [c for c in components(arr, th["accent"], 300) if 46 <= c["w"] <= 50 and 46 <= c["h"] <= 50 and c["y0"] < 120]
    refresh = [c for c in components(arr, th["accent"], 300) if 46 <= c["w"] <= 50 and 46 <= c["h"] <= 50 and c["y0"] > 120]
    print(f"{tag} header plus: {fmt(plus) or '-'} | refresh icon: {fmt(refresh) or '-'}")
for tag, fn, th, exp_y in [
    ("A-O1", "android/A-O1_receive-light-unconnected-hosts_412x915.png", LIGHT, None),
    ("A-O2", "android/A-O2_receive-dark-unconnected-empty_412x915.png", DARK, None),
    ("A-O9", "android/A-O9_receive-light-connect-failed_412x915.png", LIGHT, 464),
    ("A-O10", "android/A-O10_receive-light-first-use-empty_412x915.png", LIGHT, None),
    ("A-O3", "android/A-O3_receive-dark-receiving_412x915.png", DARK, 528),
    ("A-O14", "android/A-O14_receive-light-four-peers_412x915.png", LIGHT, 674),
    ("A-O15", "android/A-O15_receive-dark-partial-failure_412x915.png", DARK, 581),
]:
    arr = load(fn)
    r = [c for c in components(arr, th["accent"], 300) if 44 <= c["w"] <= 52 and 44 <= c["h"] <= 52 and c["y0"] > 120]
    ok = (len(r) == 1 and abs(r[0]["x0"] - 344) <= 0.5 and abs(r[0]["x1"] - 392) <= 0.5
          and abs(r[0]["w"] - 48) <= 0.5 and abs(r[0]["h"] - 48) <= 0.5
          and (exp_y is None or abs(r[0]["y0"] - exp_y) <= 0.5))
    print(f"[{'PASS' if ok else 'FAIL'}] {tag} refresh icon 48x48 right=392: {fmt(r) or '-'}")
chev_expected = {"A-O1": 4, "A-O2": 2, "A-O9": 4, "A-O5": 1, "A-O3": 4, "A-O4": 1, "A-O14": 5, "A-O15": 5}
for tag, fn, th in [
    ("A-O1", "android/A-O1_receive-light-unconnected-hosts_412x915.png", LIGHT),
    ("A-O2", "android/A-O2_receive-dark-unconnected-empty_412x915.png", DARK),
    ("A-O9", "android/A-O9_receive-light-connect-failed_412x915.png", LIGHT),
    ("A-O5", "android/A-O5_send-light-order_412x915.png", LIGHT),
    ("A-O3", "android/A-O3_receive-dark-receiving_412x915.png", DARK),
    ("A-O4", "android/A-O4_receive-light-details-full.png", LIGHT),
    ("A-O14", "android/A-O14_receive-light-four-peers_412x915.png", LIGHT),
    ("A-O15", "android/A-O15_receive-dark-partial-failure_412x915.png", DARK),
]:
    arr = load(fn)
    chev = [c for c in components(arr, th["muted"], 20) if 4 <= c["w"] <= 9 and 8 <= c["h"] <= 13 and 340 <= c["x0"] <= 360 and c["x1"] <= 370]
    chev = sorted(chev, key=lambda c: (c["y0"], c["x0"]))
    centers = [f"{(c['x0']+c['x1'])/2:.1f}" for c in chev]
    ok = len(chev) == chev_expected[tag] and all(abs((c["x0"] + c["x1"]) / 2 - 352) <= 2 for c in chev)
    print(f"[{'PASS' if ok else 'FAIL'}] {tag} 行尾 chevron（命中区 328..376、右缘 376）: {fmt(chev) or '-'} | centerX {','.join(centers) or '-'}")
for tag, fn, th, inp_c in [
    ("A-O11", "android/A-O11_manual-connect-light_412x915.png", LIGHT, "#7C7C82"),
    ("A-O12", "android/A-O12_manual-connect-dark_412x915.png", DARK, "#3F9EFF"),
    ("A-O13", "android/A-O13_clear-history-light_412x915.png", LIGHT, None),
]:
    arr = load(fn)
    cards = [c for c in components(arr, th["card"], 3000) if c["w"] >= 350 and c["h"] >= 100]
    secs = [c for c in components(arr, th["secondary"], 400) if 160 <= c["w"] <= 164 and 46 <= c["h"] <= 50]
    prims = [c for c in components(arr, th["primary"], 400) if 160 <= c["w"] <= 164 and 46 <= c["h"] <= 50]
    secs = sorted(secs, key=lambda c: c["x0"])
    line = f"{tag} modal card {fmt(cards) or '-'} | secondary {fmt(secs) or '-'} | primary {fmt(prims) or '-'}"
    if inp_c:
        mask = np.all(arr[2*350:2*566, :] == rgb(inp_c), axis=-1)
        ys, xs = np.where(mask)
        if len(xs):
            line += f" | input [{xs.min()/2:.1f}..{(xs.max()+1)/2:.1f}, y {350 + ys.min()/2:.1f}..{350 + (ys.max()+1)/2:.1f}, {(xs.max()-xs.min()+1)/2:.1f}x{(ys.max()-ys.min()+1)/2:.1f}]"
        else:
            line += " | input -"
    print(line)

print("\n== H. Android 多路接收（A-O3 2 路 / A-O14 4 路 / A-O15 部分失败 / A-O4 每路详情） ==")
card_cases = [
    ("A-O3", "android/A-O3_receive-dark-receiving_412x915.png", DARK, [(231, 376), (444, 516), (584, 656)]),
    ("A-O14", "android/A-O14_receive-light-four-peers_412x915.png", LIGHT, [(231, 522), (590, 662), (730, 776)]),
    ("A-O15", "android/A-O15_receive-dark-partial-failure_412x915.png", DARK, [(211, 429), (497, 569), (637, 709)]),
    ("A-O4", "android/A-O4_receive-light-details-full.png", LIGHT, [(208, 1121), (1166, 1415)]),
]
for tag, fn, th, exp in card_cases:
    arr = load(fn)
    cards = sorted([c for c in components(arr, th["card"], 3000) if 368 <= c["w"] <= 376 and c["h"] >= 30], key=lambda c: c["y0"])
    ok = len(cards) == len(exp) and all(
        abs(c["x0"] - 20) <= 0.5 and abs(c["x1"] - 392) <= 0.5
        and abs(c["y0"] - ey0) <= 1 and abs(c["y1"] - ey1) <= 1
        for c, (ey0, ey1) in zip(cards, exp)
    )
    print(f"[{'PASS' if ok else 'FAIL'}] {tag} 卡片 x20..392（{len(exp)} 张）: {fmt(cards)}")
arr = load("android/A-O4_receive-light-details-full.png")
vol = sorted([c for c in components(arr, "#E5E5EA", 400) if 46 <= c["w"] <= 50 and 46 <= c["h"] <= 50], key=lambda c: c["x0"])
ok = (len(vol) == 2 and abs(vol[0]["x0"] - 208) <= 0.5 and abs(vol[0]["x1"] - 256) <= 0.5
      and abs(vol[1]["x0"] - 328) <= 0.5 and abs(vol[1]["x1"] - 376) <= 0.5
      and all(abs(c["y0"] - 293) <= 0.5 and abs(c["y1"] - 341) <= 0.5 for c in vol))
print(f"[{'PASS' if ok else 'FAIL'}] A-O4 每路音量步进按钮 48x48（- 208..256 / + 328..376）: {fmt(vol)}")
big = sorted([c for c in components(arr, "#E5E5EA", 2000) if 330 <= c["w"] <= 350 and 40 <= c["h"] <= 70], key=lambda c: c["y0"])
ok = (len(big) == 2 and abs(big[0]["y0"] - 695) <= 1 and abs(big[0]["h"] - 61) <= 1
      and abs(big[1]["y0"] - 984) <= 1 and abs(big[1]["h"] - 48) <= 0.5
      and all(abs(c["x0"] - 36) <= 0.5 and abs(c["x1"] - 376) <= 0.5 for c in big))
print(f"[{'PASS' if ok else 'FAIL'}] A-O4 延迟策略未选中行 340x61 + 断开连接 340x48（卡内 36..376）: {fmt(big)}")
down = sorted([c for c in components(arr, "#636366", 20) if 4 <= c["w"] <= 11 and 4 <= c["h"] <= 9 and 340 <= c["x0"] <= 360 and c["y0"] < 300], key=lambda c: c["y0"])
ok = len(down) == 1 and abs((down[0]["x0"] + down[0]["x1"]) / 2 - 352) <= 2
print(f"[{'PASS' if ok else 'FAIL'}] A-O4 展开行 chevron-down（命中区 328..376）: {fmt(down) or '-'}")

print("\n== I. Android 紧凑错误提示（A-O9 错误条 / A-O15 失败行重试，2026-12-24） ==")
arr = load("android/A-O9_receive-light-connect-failed_412x915.png")
bar = [c for c in components(arr, "#FDECEA", 1000) if 360 <= c["w"] <= 380 and 44 <= c["h"] <= 52]
cards = sorted([c for c in components(arr, "#FFFFFF", 3000) if 360 <= c["w"] <= 380 and c["h"] >= 30], key=lambda c: c["y0"])
mask = np.all(arr[2*191:2*239, 2*300:2*392] == rgb("#0062CE"), axis=-1)
ys, xs = np.where(mask)
retry = (300 + xs.min() / 2, 191 + ys.min() / 2, 300 + (xs.max() + 1) / 2, 191 + (ys.max() + 1) / 2) if len(xs) else None
ok = (len(bar) == 1 and abs(bar[0]["x0"] - 20) <= 0.5 and abs(bar[0]["x1"] - 392) <= 0.5
      and abs(bar[0]["y0"] - 191) <= 0.5 and abs(bar[0]["y1"] - 239) <= 0.5
      and len(cards) == 2 and all(abs(c["x0"] - 20) <= 0.5 and abs(c["x1"] - 392) <= 0.5 for c in cards)
      and abs(cards[0]["y0"] - 307) <= 1 and abs(cards[0]["y1"] - 452) <= 1
      and abs(cards[1]["y0"] - 520) <= 1 and abs(cards[1]["y1"] - 665) <= 1
      and retry is not None and 328 <= retry[0] <= 340 and retry[2] <= 376)
print(f"[{'PASS' if ok else 'FAIL'}] A-O9 错误条 20..392 / y 191..239（372x48）+ 重试文本 {retry} + 历史/主机卡 {fmt(cards)}")
arr = load("android/A-O15_receive-dark-partial-failure_412x915.png")
mask = np.all(arr[2*290:2*350, 2*276:2*324] == rgb("#3F9EFF"), axis=-1)
ys, xs = np.where(mask)
if len(xs):
    rx0, ry0 = 276 + xs.min() / 2, 290 + ys.min() / 2
    rx1, ry1 = 276 + (xs.max() + 1) / 2, 290 + (ys.max() + 1) / 2
else:
    rx0 = ry0 = rx1 = ry1 = -1
ok = len(xs) > 40 and abs((rx0 + rx1) / 2 - 300) <= 2
print(f"[{'PASS' if ok else 'FAIL'}] A-O15 失败行重试图标（48dp 命中区 276..324，glyph [{rx0:.1f}..{rx1:.1f}, y {ry0:.1f}..{ry1:.1f}]）")

print("\n== J. 设备命名（A-O8 设备行 / A-O16·A-O17 弹窗 / PC-O6 设备行 / PC-O9 弹窗，2026-12-24） ==")
arr = load("android/A-O8_settings-dark-receiving-strip_412x915.png")
cards = sorted([c for c in components(arr, "#1C1C1E", 3000) if 368 <= c["w"] <= 376 and c["h"] >= 30], key=lambda c: c["y0"])
chev = [c for c in components(arr, "#AEAEB2", 20) if 4 <= c["w"] <= 9 and 8 <= c["h"] <= 13 and 340 <= c["x0"] <= 360 and 160 <= c["y0"] <= 220]
ok = (len(cards) == 3
      and all(abs(c["x0"] - 20) <= 0.5 and abs(c["x1"] - 392) <= 0.5 for c in cards)
      and abs(cards[0]["y0"] - 155) <= 1 and abs(cards[0]["y1"] - 227) <= 1
      and abs(cards[1]["y0"] - 280) <= 1 and abs(cards[1]["y1"] - 408) <= 1
      and abs(cards[2]["y0"] - 461) <= 1 and abs(cards[2]["y1"] - 529) <= 1
      and len(chev) == 1 and abs((chev[0]["x0"] + chev[0]["x1"]) / 2 - 352) <= 2
      and cards[-1]["y1"] < 560)
print(f"[{'PASS' if ok else 'FAIL'}] A-O8 设备卡/更新卡/关于卡 x20..392: {fmt(cards)} | 设备行 chevron: {fmt(chev)}")
for tag, fn, th, card_c, ring_c, sec_c, pri_c in [
    ("A-O16", "android/A-O16_settings-device-name-light_412x915.png", LIGHT, "#FFFFFF", "#0071EC", "#E5E5EA", "#0071EC"),
    ("A-O17", "android/A-O17_settings-device-name-dark_412x915.png", DARK, "#1C1C1E", "#3F9EFF", "#2C2C2E", "#0974DF"),
]:
    arr = load(fn)
    modal = [c for c in components(arr, card_c, 3000) if c["w"] >= 350 and c["h"] >= 150]
    ring = [c for c in components(arr, ring_c, 200) if 300 <= c["w"] <= 340 and 44 <= c["h"] <= 52 and 400 <= c["y0"] <= 490]
    sec = [c for c in components(arr, sec_c, 300) if 160 <= c["w"] <= 164 and 46 <= c["h"] <= 50]
    pri = [c for c in components(arr, pri_c, 300) if 160 <= c["w"] <= 164 and 46 <= c["h"] <= 50]
    sec = sorted(sec, key=lambda c: c["x0"])
    pri = sorted(pri, key=lambda c: c["x0"])
    ok = (len(modal) == 1 and abs(modal[0]["x0"] - 20) <= 0.5 and abs(modal[0]["x1"] - 392) <= 0.5
          and abs(modal[0]["y0"] - 362) <= 0.5 and abs(modal[0]["y1"] - 554) <= 0.5
          and len(ring) == 1 and abs(ring[0]["x0"] - 40) <= 0.5 and abs(ring[0]["x1"] - 372) <= 0.5
          and abs(ring[0]["y0"] - 422) <= 0.5 and abs(ring[0]["y1"] - 470) <= 0.5
          and len(sec) == 1 and abs(sec[0]["x0"] - 40) <= 0.5 and abs(sec[0]["x1"] - 202) <= 0.5
          and len(pri) == 1 and abs(pri[0]["x0"] - 210) <= 0.5 and abs(pri[0]["x1"] - 372) <= 0.5
          and abs(sec[0]["y0"] - 486) <= 0.5 and abs(sec[0]["y1"] - 534) <= 0.5
          and abs(pri[0]["y0"] - 486) <= 0.5 and abs(pri[0]["y1"] - 534) <= 0.5)
    print(f"[{'PASS' if ok else 'FAIL'}] {tag} 弹窗 372x192 + 输入 {fmt(ring)} + 按钮 {fmt(sec + pri)}")
# A-O16 背景必须为浅色设置页（40% 黑色遮罩压暗后：canvas #F2F2F7→145,145,148；卡片 #FFFFFF→153；查看按钮 #E5E5EA→137；激活 Tab #0062CE→0,59,124）
arr = load("android/A-O16_settings-device-name-light_412x915.png")
def count_rgb(a, rgbv, y0, y1, x0=0, x1=412):
    return int(np.all(a[2*y0:2*y1, 2*x0:2*x1] == np.array(rgbv, dtype=np.uint8), axis=-1).sum())
bg_canvas = count_rgb(arr, (145, 145, 148), 240, 360, 0, 20)
card_dev = count_rgb(arr, (153, 153, 153), 155, 227, 20, 392)
strip_btn = count_rgb(arr, (137, 137, 140), 782, 846, 320, 396)
tab_blue = count_rgb(arr, (0, 59, 124), 846, 915, 0, 412)
ok = bg_canvas > 5000 and card_dev > 50000 and strip_btn > 3000 and tab_blue > 100
print(f"[{'PASS' if ok else 'FAIL'}] A-O16 背景浅色（压暗 40%）：canvas {bg_canvas} / 设备卡 {card_dev} / 查看按钮 {strip_btn} / 激活 Tab {tab_blue}")
arr = load("pc/PC-O6_settings-light_1100x1100.png")
cards = sorted([c for c in components(arr, "#FFFFFF", 5000) if c["w"] >= 700 and c["h"] >= 30], key=lambda c: c["y0"])
edit = [c for c in components(arr, "#E5E5EA", 150) if 40 <= c["w"] <= 56 and 28 <= c["h"] <= 36 and 900 <= c["x0"] <= 1010 and 150 <= c["y0"] <= 250]
divs = sorted([c for c in components(arr, "#D1D1D6", 10) if c["w"] >= 700 and c["h"] <= 2 and 150 <= c["y0"] <= 400], key=lambda c: c["y0"])
ok = (len(cards) == 5 and abs(cards[0]["x0"] - 268) <= 0.5 and abs(cards[0]["x1"] - 1068) <= 0.5
      and abs(cards[0]["y0"] - 164) <= 1 and abs(cards[0]["y1"] - 352) <= 1
      and len(edit) == 1 and abs(edit[0]["x0"] - 1004) <= 0.5 and abs(edit[0]["x1"] - 1052) <= 0.5
      and abs(edit[0]["y0"] - 180) <= 0.5 and abs(edit[0]["y1"] - 212) <= 0.5
      and len(divs) >= 2 and abs(divs[0]["y0"] - 228) <= 0.5 and abs(divs[1]["y0"] - 286) <= 0.5
      and abs(cards[-1]["y1"] - 1073) <= 1 and cards[-1]["y1"] < 1090)
print(f"[{'PASS' if ok else 'FAIL'}] PC-O6 通用卡 y164..352 + 编辑按钮 {fmt(edit)}（右缘 1052）+ 分隔线 y {[round(d['y0'],1) for d in divs[:2]]} + 末卡底 {cards[-1]['y1'] if cards else '-'}")
arr = load("pc/PC-O9_settings-device-name_1100x1100.png")
modal = [c for c in components(arr, "#FFFFFF", 3000) if 390 <= c["w"] <= 410 and 150 <= c["h"] <= 170]
ring = [c for c in components(arr, "#0071EC", 200) if 340 <= c["w"] <= 380 and 28 <= c["h"] <= 36 and 500 <= c["y0"] <= 570]
sec = [c for c in components(arr, "#E5E5EA", 300) if 160 <= c["w"] <= 190 and 28 <= c["h"] <= 36 and 560 <= c["y0"] <= 640]
pri = [c for c in components(arr, "#0071EC", 300) if 160 <= c["w"] <= 190 and 28 <= c["h"] <= 36 and 560 <= c["y0"] <= 640]
ok = (len(modal) == 1 and abs(modal[0]["x0"] - 350) <= 0.5 and abs(modal[0]["x1"] - 750) <= 0.5
      and abs(modal[0]["y0"] - 470) <= 0.5 and abs(modal[0]["y1"] - 630) <= 0.5
      and len(ring) == 1 and abs(ring[0]["x0"] - 370) <= 0.5 and abs(ring[0]["x1"] - 730) <= 0.5
      and abs(ring[0]["y0"] - 530) <= 0.5 and abs(ring[0]["y1"] - 562) <= 0.5
      and len(sec) == 1 and abs(sec[0]["x0"] - 370) <= 0.5 and abs(sec[0]["x1"] - 546) <= 0.5
      and len(pri) == 1 and abs(pri[0]["x0"] - 554) <= 0.5 and abs(pri[0]["x1"] - 730) <= 0.5
      and abs(sec[0]["y0"] - 578) <= 0.5 and abs(sec[0]["y1"] - 610) <= 0.5
      and abs(pri[0]["y0"] - 578) <= 0.5 and abs(pri[0]["y1"] - 610) <= 0.5)
print(f"[{'PASS' if ok else 'FAIL'}] PC-O9 弹窗 400x160 + 输入 {fmt(ring)} + 按钮 {fmt(sec + pri)}")
