# Sheets 4 and 5 of the PENTAFRAME dock: PF-3 and PF-6 with dimensions, and how the station is wired.
# Drawn in Russian into ru/ like gen.py; i18n.py makes the English ones.
import os

_src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "gen.py"), encoding="utf-8").read()
exec(_src[: _src.index("# ---------------- Sheet 1")])  # the drawing helpers (r, t, dim_h, dim_v, coil, svg, frame)

NODE_W, NODE_D, NODE_H = 179.0, 182.9, 34.5  # Lenovo Tiny
TRAY_H, PITCH = 40.0, 45.0

# ---------------- Sheet 4: PF-3 and PF-6 ----------------
b = [t(30, 50, "PF-3 и PF-6 — настольные корпуса (те же лотки, кабели и платы слотов, что в PF-9)", "h")]

# PF-3 front: 260 x 210, three nodes stacked flat, service bay below
W, H = 260.0, 210.0
ox, oy = 60, 120
X = lambda mm: ox + mm * S
Y = lambda mm: oy + mm * S
b.append(t(ox, oy - 34, "PF-3 — вид спереди", "h2"))
b.append(r(X(0), Y(0), W * S, H * S, "l"))
for i in range(3):
    y = 8 + i * PITCH
    b.append(r(X((W - 190) / 2), Y(y), 190 * S, TRAY_H * S, "f", 'style="fill:#dde2e6"'))
    b.append(r(X((W - 190) / 2 + 6), Y(y + 6), 14, 14, "f", f'style="fill:{ACC}"'))
    b.append(t(X((W - 190) / 2 + 30), Y(y + 24), f"слот {i + 1}", "s"))
sy = 8 + 3 * PITCH + 4
b.append(r(X(8), Y(sy), (W - 16) * S, (H - sy - 8) * S, "f", 'style="fill:#e2e6ea"'))
b.append(r(X(14), Y(sy + 8), 70 * S, 26 * S, "f", 'style="fill:#20262b"'))
b.append(t(X(14), Y(sy + 44), "контроллер с экраном", "s"))
b.append(t(X(110), Y(sy + 24), "БП LRS-350-48 и свитч — сзади", "s"))
b.append(dim_h(X(0), X(W), Y(H) + 26, "260"))
b.append(dim_v(X(W) + 26, Y(0), Y(H), "210"))
b.append(dim_v(X(-6) - 20, Y(8), Y(8 + PITCH), "шаг 45"))

# PF-3 side section: depth 320
D = 320.0
ox2 = ox + W * S + 110
X2 = lambda mm: ox2 + mm * S
b.append(t(ox2, oy - 34, "PF-3 — разрез сбоку (перед слева)", "h2"))
b.append(r(X2(0), Y(0), D * S, H * S, "l"))
for i in range(3):
    y = 8 + i * PITCH
    b.append(r(X2(4), Y(y), 210 * S, TRAY_H * S, "f", 'style="fill:#dde2e6"'))
    b.append(coil(X2(214), X2(284), Y(y + TRAY_H / 2), 9, 5, ACC))
b.append(r(X2(284), Y(4), 8 * S, (sy - 6) * S, "f", 'style="fill:#c9d1d8"'))
b.append(t(X2(250), Y(sy - 2), "платы слотов", "s", "middle"))
b.append(r(X2(300), Y(10), 14 * S, 110 * S, "f", 'style="fill:#b9c3cb"'))
b.append(t(X2(250), Y(sy + 24), "вентилятор 120 мм", "s"))
b.append(r(X2(12), Y(sy + 6), 215 * S, 30 * S, "f", 'style="fill:#e2e6ea"'))
b.append(t(X2(20), Y(sy + 26), "БП 48 В LRS-350 (лёжа)", "s"))
b.append(dim_h(X2(4), X2(214), Y(-8), "лоток 210"))
b.append(dim_h(X2(214), X2(284), Y(-8), "кольца 70"))
b.append(dim_h(X2(0), X2(D), Y(H) + 26, "320"))
b.append(t(ox2, Y(H) + 62, "Воздух: спереди → назад, вентилятор на задней стенке выдувает.", "s"))

# PF-6 front: 300 x 265, six nodes on edge
W6, H6 = 300.0, 280.0
oy6 = oy + H * S + 150
Y6 = lambda mm: oy6 + mm * S
b.append(t(ox, oy6 - 34, "PF-6 — вид спереди", "h2"))
b.append(r(X(0), Y6(0), W6 * S, H6 * S, "l"))
x0 = (W6 - 6 * PITCH) / 2
for i in range(6):
    x = x0 + i * PITCH + 2.5
    b.append(r(X(x), Y6(8), TRAY_H * S, 190 * S, "f", 'style="fill:#dde2e6"'))
    b.append(r(X(x + 6), Y6(14), 14, 14, "f", f'style="fill:{ACC}"'))
    b.append(t(X(x + TRAY_H / 2), Y6(110), str(i + 1), "h2", "middle"))
sy6 = 8 + 190 + 4
b.append(r(X(8), Y6(sy6), (W6 - 16) * S, (H6 - sy6 - 8) * S, "f", 'style="fill:#e2e6ea"'))
b.append(r(X(14), Y6(sy6 + 10), 70 * S, 26 * S, "f", 'style="fill:#20262b"'))
b.append(t(X(100), Y6(sy6 + 22), "БП RSP-750-48 лёжа, свитчи — сзади", "s"))
b.append(dim_h(X(0), X(W6), Y6(H6) + 26, "300"))
b.append(dim_v(X(W6) + 26, Y6(0), Y6(H6), "280"))
b.append(dim_h(X(x0 + 2.5), X(x0 + PITCH + 2.5), Y6(-8), "45"))

# PF-6 side section: depth 350
D6 = 350.0
b.append(t(ox2, oy6 - 34, "PF-6 — разрез сбоку", "h2"))
b.append(r(X2(0), Y6(0), D6 * S, H6 * S, "l"))
b.append(r(X2(4), Y6(8), 210 * S, 190 * S, "f", 'style="fill:#dde2e6"'))
b.append(t(X2(60), Y6(100), "узел на ребре (179 высота)", "s"))
for k in range(3):
    b.append(coil(X2(214), X2(284), Y6(60 + k * 40), 9, 5, ACC))
b.append(r(X2(284), Y6(8), 8 * S, 190 * S, "f", 'style="fill:#c9d1d8"'))
b.append(r(X2(300), Y6(20), 25 * S, 160 * S, "f", 'style="fill:#b9c3cb"'))
b.append(t(X2(296), Y6(196), "2 × 120 мм", "s"))
b.append(r(X2(30), Y6(sy6 + 3), 278 * S, 63.5 * S, "f", 'style="fill:#e2e6ea"'))
b.append(t(X2(40), Y6(sy6 + 34), "БП RSP-750-48: 278 × 127 × 63.5 мм", "s"))
b.append(dim_h(X2(0), X2(D6), Y6(H6) + 26, "350"))
b.append(t(ox2, Y6(H6) + 62, "Высота 280, а не 250: под узлами нужна полка ~70 мм для RSP-750 высотой 63.5 мм.", "s"))

W4, H4 = 1500, int(oy6 + H6 * S + 140)
s4 = svg(W4, H4, "".join(b) + frame(W4, H4, "PF-3 и PF-6", 4))

# ---------------- Sheet 5: wiring of the station ----------------
b = [t(30, 50, "Схема соединений станции (PF-9; PF-3 и PF-6 — то же с 3 и 6 слотами)", "h")]


def box(x, y, w, h, title, sub="", fill="#eef0f2"):
    out = r(x, y, w, h, "f", f'style="fill:{fill}"') + t(x + 10, y + 22, title, "h2")
    for i, line in enumerate(sub.split("\n") if sub else []):
        out += t(x + 10, y + 42 + i * 16, line, "s")
    return out


def wire(pts, color=INK, w=2.0, dash=""):
    d = " ".join(f"{x:.0f},{y:.0f}" for x, y in pts)
    return f'<polyline points="{d}" fill="none" stroke="{color}" stroke-width="{w}" {"stroke-dasharray=" + chr(34) + dash + chr(34) if dash else ""}/>'


RED, BLUE, GREEN, GREY = "#c0392b", "#2c6fb7", "#2e8b57", "#7a848c"
b.append(box(40, 90, 200, 90, "230 В", "сеть, вилка C14\nс выключателем"))
b.append(box(300, 90, 240, 90, "БП RSP-750-48", "48 В · 15.7 А\nDC_OK, удалённое вкл/выкл"))
b.append(wire([(240, 135), (300, 135)], GREY, 3))
b.append(box(620, 90, 250, 90, "Контроллер станции", "RP2040 + W5500 · экран\nвентиляторы · датчики"))
b.append(wire([(540, 160), (620, 160)], GREY, 1.5, "5,4"))
b.append(t(546, 176, "DC_OK, вкл/выкл", "s"))
b.append(box(940, 90, 240, 90, "Свитч управления", "100 Мбит, 16 портов\nотдельная сеть"))
b.append(wire([(870, 120), (940, 120)], GREEN, 2))
b.append(t(874, 114, "100М", "s"))
# the 48 V bus
b.append(wire([(420, 180), (420, 250)], RED, 5))
b.append(wire([(80, 250), (1220, 250)], RED, 5))
b.append(t(440, 244, "шина 48 В: платы слотов цепочкой XT30, предохранитель на каждой", "s"))
b.append(wire([(700, 180), (700, 250)], RED, 2))
# ribbons (I2C + console) and the management network above the bus
b.append(wire([(760, 180), (760, 205), (80, 205)], GREY, 1.4, "2,3"))
b.append(wire([(1060, 180), (1060, 222), (260, 222)], GREEN, 1.4, "6,4"))
slots = [1, 2, 3, 9]
for i, n in enumerate(slots):
    x = 60 + i * 290
    b.append(box(x, 300, 230, 130, f"Плата слота {n}", "защита и вкл/выкл (LTC4364)\n48 → 20 В, 5 А (TPS54560B)\nватты (INA226) · USB-хаб,\nсеть 100М (LAN9512), консоль"))
    b.append(wire([(x + 115, 250), (x + 115, 300)], RED, 3))
    b.append(wire([(x + 20, 205), (x + 20, 300)], GREY, 1.4, "2,3"))
    b.append(wire([(x + 210, 222), (x + 210, 300)], GREEN, 1.4, "6,4"))
    b.append(box(x + 20, 520, 190, 80, f"Узел {n}", "Lenovo Tiny на лотке\n20 В · USB · Ethernet", "#dde2e6"))
    b.append(wire([(x + 70, 430), (x + 70, 520)], RED, 3))
    b.append(t(x + 74, 480, "20 В", "s"))
    b.append(wire([(x + 160, 430), (x + 160, 520)], BLUE, 2))
    b.append(t(x + 164, 480, "USB", "s"))
    b.append(wire([(x + 115, 600), (x + 115, 660)], GREEN, 2.5))
    b.append(t(x + 119, 636, "1 Гбит", "s"))
    if n == 3:
        b.append(t(x + 255, 370, "…", "h"))
b.append(box(60, 660, 1100, 60, "Свитч данных: 1 Гбит, 16 портов · аплинк в домашнюю сеть или к другим станциям"))
b.append(t(30, 760, "Каждый узел подключён тремя кольцевыми кабелями (лист 2): красный — 20 В, синий — USB (сеть управления и консоль), зелёный — Ethernet 1 Гбит.", "t"))
b.append(t(30, 784, "Плата слота: свой порт 100 Мбит в свитч управления (пунктир) и свой шлейф 10 проводов к контроллеру (точки): I²C и консоль.", "t"))
b.append(t(30, 808, "Если контроллер не работает, все слоты остаются включёнными: SLOT_EN подтянут к питанию на каждой плате.", "t"))
b.append(t(30, 832, "Электрические схемы: kicad/slot-board.pdf и kicad/controller.pdf (KiCad 7).", "t"))
W5, H5 = 1300, 920
s5 = svg(W5, H5, "".join(b) + frame(W5, H5, "схема соединений", 5))

os.makedirs("ru", exist_ok=True)
for name, s in [("sheet4-pf3-pf6.svg", s4), ("sheet5-wiring.svg", s5)]:
    open(os.path.join("ru", name), "w").write(s)
print("ok: ru/sheet4-5; now run: python3 i18n.py")
