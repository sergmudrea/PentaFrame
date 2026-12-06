# Generates technical drawings (SVG) of the PENTAFRAME dock from dimensions in mm.
import math
S = 1.6  # px per mm
INK = "#1d2327"; DIM = "#5b6670"; ACC = "#d9861a"; FILL = "#eef0f2"; TINY = "#2b3136"
CSS = f"""<style>
text{{font-family:'DejaVu Sans',Arial,sans-serif;fill:{INK}}}
.t{{font-size:13px}} .s{{font-size:11px;fill:{DIM}}} .h{{font-size:20px;font-weight:700}} .h2{{font-size:15px;font-weight:700}}
.m{{font-family:'DejaVu Sans Mono',monospace;font-size:11px;fill:{DIM}}}
.l{{stroke:{INK};stroke-width:1.2;fill:none}} .f{{stroke:{INK};stroke-width:1.2;fill:{FILL}}}
.d{{stroke:{DIM};stroke-width:.8;fill:none}} .a{{stroke:{ACC};stroke-width:2;fill:none}}
</style>"""

def r(x, y, w, h, cls="f", extra=""):
    return f'<rect x="{x:.1f}" y="{y:.1f}" width="{w:.1f}" height="{h:.1f}" class="{cls}" {extra}/>'
def t(x, y, s, cls="t", anchor="start"):
    return f'<text x="{x:.1f}" y="{y:.1f}" class="{cls}" text-anchor="{anchor}">{s}</text>'
def dim_h(x1, x2, y, label):
    return (f'<line x1="{x1:.1f}" y1="{y:.1f}" x2="{x2:.1f}" y2="{y:.1f}" class="d" marker-start="url(#ar)" marker-end="url(#ar)"/>'
            f'<line x1="{x1:.1f}" y1="{y-6:.1f}" x2="{x1:.1f}" y2="{y+6:.1f}" class="d"/><line x1="{x2:.1f}" y1="{y-6:.1f}" x2="{x2:.1f}" y2="{y+6:.1f}" class="d"/>'
            + t((x1+x2)/2, y-5, label, "m", "middle"))
def dim_v(x, y1, y2, label):
    return (f'<line x1="{x:.1f}" y1="{y1:.1f}" x2="{x:.1f}" y2="{y2:.1f}" class="d" marker-start="url(#ar)" marker-end="url(#ar)"/>'
            f'<line x1="{x-6:.1f}" y1="{y1:.1f}" x2="{x+6:.1f}" y2="{y1:.1f}" class="d"/><line x1="{x-6:.1f}" y1="{y2:.1f}" x2="{x+6:.1f}" y2="{y2:.1f}" class="d"/>'
            f'<text x="{x+6:.1f}" y="{(y1+y2)/2:.1f}" class="m" transform="rotate(-90 {x+6:.1f} {(y1+y2)/2:.1f})" text-anchor="middle">{label}</text>')
def coil(x1, x2, y, turns, amp=5, color=INK, w=1.4):
    pts = []
    n = 220
    for i in range(n + 1):
        u = i / n
        pts.append(f"{x1 + (x2-x1)*u:.1f},{y + amp*math.sin(u*turns*2*math.pi):.1f}")
    return f'<polyline points="{" ".join(pts)}" fill="none" stroke="{color}" stroke-width="{w}"/>'
DEFS = f'<defs><marker id="ar" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse"><path d="M0,2 L10,5 L0,8" fill="{DIM}"/></marker></defs>'
def svg(w, h, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">{CSS}{DEFS}<rect width="{w}" height="{h}" fill="#fff"/>{body}</svg>'
def frame(w, h, title, sheet):
    return (r(10, 10, w-20, h-20, "l") + r(w-330, h-62, 320, 52, "l") +
            t(w-320, h-40, "PENTAFRAME · док-станция PF", "h2") + t(w-320, h-20, f"{title} · лист {sheet}/3 · мм", "s"))

# ---------------- Sheet 1: PF-9 front + side section ----------------
U = 44.45
W_EAR, W_BODY, H = 482.6, 440.0, 6*U
PITCH, TRAY_W = 45.0, 40.0
ox, oy = 50, 90
b = [t(30, 50, "PF-9 — 19&quot; стойка 6U на 9 узлов (узлы стоят вертикально, как книги)", "h")]
# front view
X = lambda mm: ox + mm*S
Y = lambda mm: oy + mm*S
b.append(t(ox, oy-14, "Вид спереди", "h2"))
b.append(r(X(0), Y(0), W_EAR*S, H*S, "l"))
ear = (W_EAR - W_BODY)/2
b.append(r(X(ear), Y(0), W_BODY*S, H*S, "f"))
for ex in (0, W_EAR-ear):
    for hy in (U*0.5, U*2.5, U*5.5):
        b.append(f'<circle cx="{X(ex+ear/2):.1f}" cy="{Y(hy):.1f}" r="4" class="l"/>')
# service shelf
b.append(r(X(ear), Y(0), W_BODY*S, U*S, "f", f'style="fill:#e2e6ea"'))
for i in range(28):
    for j in range(3):
        b.append(f'<circle cx="{X(ear+12+i*4.2):.1f}" cy="{Y(12+j*10):.1f}" r="1.4" fill="{DIM}"/>')
b.append(r(X(ear+150), Y(9), 70*S, 26*S, "f", 'style="fill:#20262b"'))
b.append(t(X(ear+185), Y(20), "PF-9 · 9/9", "m", "middle").replace('class="m"', 'class="m" style="fill:#7fe0a5"'))
b.append(t(X(ear+185), Y(29), "512W · 41°C", "m", "middle").replace('class="m"', 'class="m" style="fill:#7fe0a5"'))
for i in range(9):
    b.append(f'<circle cx="{X(ear+240+i*12):.1f}" cy="{Y(22):.1f}" r="3" fill="{"#4fbf7f" if i!=6 else ACC}"/>')
b.append(f'<circle cx="{X(ear+W_BODY-25):.1f}" cy="{Y(22):.1f}" r="9" class="l"/>')
b.append(t(X(ear+W_BODY-25), Y(41), "питание", "s", "middle"))
# blade bay
bay_top = U
b.append(r(X(ear+4), Y(bay_top+4), (W_BODY-8)*S, (5*U-8)*S, "l"))
margin = (W_BODY - 9*PITCH)/2
for i in range(9):
    x0 = ear + margin + i*PITCH + (PITCH-TRAY_W)/2
    ty, th = bay_top + 12, 5*U - 22
    b.append(r(X(x0), Y(ty), TRAY_W*S, th*S, "f", f'style="fill:{"#dde2e6" if i!=3 else "#f6e7d2"}"'))
    b.append(r(X(x0+6), Y(ty+8), (TRAY_W-12)*S, 16*S, "f", f'style="fill:{ACC}"'))
    b.append(t(X(x0+TRAY_W/2), Y(ty+20), str(i+1), "h2", "middle").replace('class="h2"', 'class="h2" style="fill:#1a1206"'))
    b.append(f'<circle cx="{X(x0+13):.1f}" cy="{Y(ty+33):.1f}" r="3" fill="#4fbf7f"/><circle cx="{X(x0+27):.1f}" cy="{Y(ty+33):.1f}" r="3" fill="{ACC if i==3 else "#c8cdd2"}"/>')
    for k in range(10):
        b.append(f'<line x1="{X(x0+8):.1f}" y1="{Y(ty+48+k*9):.1f}" x2="{X(x0+TRAY_W-8):.1f}" y2="{Y(ty+48+k*9):.1f}" class="d"/>')
    b.append(r(X(x0+8), Y(ty+th-28), (TRAY_W-16)*S, 18*S, "l"))
b.append(dim_h(X(0), X(W_EAR), Y(H)+28, "482.6 (19&quot;)"))
b.append(dim_h(X(ear), X(ear+W_BODY), Y(H)+52, "440 корпус"))
x9 = ear + margin
b.append(dim_h(X(x9), X(x9+PITCH), Y(H)+4+0, ""))
b.append(t(X(x9+PITCH/2), Y(H)+18, "шаг 45", "m", "middle"))
b.append(dim_v(X(W_EAR)+18, Y(0), Y(U), "1U 44.45"))
b.append(dim_v(X(W_EAR)+18, Y(U), Y(H), "5U 222.25"))
b.append(dim_v(X(W_EAR)+48, Y(0), Y(H), "6U 266.7"))
b.append(t(X(ear+4), Y(H)+80, "Лоток 4 выдвинут на обслуживание · номер и два светодиода на каждом лотке: зелёный — питание, жёлтый — статус от pf-registry", "s"))

# side section
sx0, sy0 = 50, 680
SX = lambda mm: sx0 + mm*S
SY = lambda mm: sy0 + mm*S
D = 350
b.append(t(sx0, sy0-14, "Разрез сбоку (через лоток)", "h2"))
b.append(r(SX(0), SY(0), D*S, H*S, "l"))
b.append(r(SX(0), SY(0), D*S, U*S, "f", 'style="fill:#e2e6ea"'))
b.append(t(SX(8), SY(27), "1U полка: БП 48 В · свитч данных 1 Гбит · свитч управления · контроллер (лист 3)", "s"))
ty = U + 12; th = 5*U - 22
b.append(r(SX(0), SY(ty), 12*S, th*S, "f", f'style="fill:{ACC}"'))
b.append(r(SX(12), SY(ty), 198*S, th*S, "l"))
b.append(r(SX(13.5), SY(ty+4), 182.9*S, 179*S, "f", f'style="fill:{TINY}"'))
b.append(t(SX(13.5+91), SY(ty+95), "ThinkCentre M600 Tiny", "t", "middle").replace('class="t"', 'class="t" style="fill:#fff"'))
b.append(t(SX(13.5+91), SY(ty+113), "182.9 × 179 × 34.5", "m", "middle").replace('class="m"', 'class="m" style="fill:#c8cdd2"'))
b.append(r(SX(197), SY(ty), 13*S, th*S, "f", 'style="fill:#cfd5da"'))
b.append(t(SX(203), SY(ty-4), "панель лотка", "s", "middle"))
for k, (yy, lab) in enumerate([(ty+40, "20 В"), (ty+95, "RJ45"), (ty+150, "USB")]):
    b.append(coil(SX(210), SX(280), SY(yy), 9, 6, [INK, "#2f6db5", "#6b7a88"][k], 1.6))
    b.append(t(SX(245), SY(yy-12), lab, "s", "middle"))
b.append(t(SX(245), SY(ty+170), "спирали", "s", "middle"))
b.append(t(SX(245), SY(ty+180), "сжаты", "s", "middle"))
b.append(r(SX(280), SY(U+4), 10*S, (5*U-8)*S, "f", 'style="fill:#a9d3b6"'))
b.append(f'<text x="{SX(287):.1f}" y="{SY(U+110):.1f}" class="s" transform="rotate(-90 {SX(287):.1f} {SY(U+110):.1f})" text-anchor="middle">объединительная плата</text>')
b.append(t(SX(285), SY(U)-4+0, "", "s", "middle"))
b.append(t(SX(292), SY(U+3)+14, "", "s"))
for k in range(2):
    fy = U + 15 + k*105
    b.append(r(SX(318), SY(fy), 25*S, 100*S, "f"))
    b.append(f'<line x1="{SX(318):.1f}" y1="{SY(fy+50):.1f}" x2="{SX(343):.1f}" y2="{SY(fy+50):.1f}" class="d"/>')
b.append(t(SX(330), SY(H+14), "вентиляторы", "s", "middle"))
b.append(f'<path d="M{SX(-30):.1f},{SY(U+110):.1f} L{SX(-6):.1f},{SY(U+110):.1f}" class="a" marker-end="url(#ar)"/>')
b.append(f'<path d="M{SX(346):.1f},{SY(U+110):.1f} L{SX(372):.1f},{SY(U+110):.1f}" class="a" marker-end="url(#ar)"/>')
b.append(t(SX(-30), SY(U+100), "воздух", "s"))
b.append(dim_h(SX(0), SX(D), SY(H)+40, "глубина 350"))
b.append(dim_h(SX(0), SX(210), SY(H)+64, "лоток 210"))
b.append(dim_h(SX(210), SX(280), SY(H)+64, "70"))
b.append(dim_h(SX(0), SX(150), SY(H)+92, "ход выдвижения 150"))
b.append(t(SX(160), SY(H)+92+4, "— спирали растягиваются 70 → 220", "s"))
# notes
nx = 690
notes = ["Узел стоит на ребре: 34.5 мм толщина → лоток 40 мм → шаг 45 мм.",
         "9 × 45 = 405 мм из 440 мм ширины корпуса; по 5 мм зазоры для воздуха.",
         "Воздух спереди назад, как у самих Tiny: забор через решётку лотков,",
         "выдув двумя-тремя вентиляторами 120 мм с ШИМ от контроллера.",
         "Лоток выдвигается на 150 мм на телескопических направляющих",
         "и остаётся подключённым: спиральные кабели 70 → 220 мм.",
         "Вес: 9 × 1.3 кг узлы + ~6 кг корпус ≈ 18 кг — нужны задние опоры в стойке.",
         "",
         "Две физические сети: данные — 1 Гбит по встроенной карте узла,",
         "управление — 100 Мбит по USB через свой свитч. Служебный трафик",
         "не отнимает гигабит, а если встроенная карта умрёт, узел доступен по USB."]
b.append(t(nx, 700, "Ключевые решения", "h2"))
for i, n in enumerate(notes):
    b.append(t(nx, 724 + i*20, n, "t"))
W1, H1 = 1400, 1280
s1 = svg(W1, H1, "".join(b) + frame(W1, H1, "PF-9: виды", 1))

# ---------------- Sheet 2: tray ----------------
b = [t(30, 50, "Лоток узла: сменный под модель, задняя панель одинаковая для всех", "h")]
tx0, ty0 = 80, 150
TX = lambda mm: tx0 + mm*2.6
TY = lambda mm: ty0 + mm*2.6
b.append(t(tx0, ty0-20, "Лоток под ThinkCentre M600 Tiny — вид сбоку (большая грань)", "h2"))
b.append(r(TX(0), TY(0), 12*2.6, 195*2.6, "f", f'style="fill:{ACC}"'))
b.append(t(TX(6), TY(100), "передняя рамка", "s", "middle").replace('<text', f'<text transform="rotate(-90 {TX(6):.1f} {TY(100):.1f})"'))
b.append(r(TX(12), TY(0), 185*2.6, 195*2.6, "l"))
b.append(r(TX(13), TY(8), 182.9*2.6, 179*2.6, "f", f'style="fill:{TINY}"'))
b.append(t(TX(13+91), TY(80), "M600 Tiny", "h2", "middle").replace('class="h2"', 'class="h2" style="fill:#fff"'))
b.append(t(TX(13+91), TY(96), "кладётся на ребро, фиксируется", "s", "middle").replace('class="s"', 'class="s" style="fill:#c8cdd2"'))
b.append(t(TX(13+91), TY(108), "двумя упорами и защёлкой", "s", "middle").replace('class="s"', 'class="s" style="fill:#c8cdd2"'))
# rear ports of tiny (schematic)
ports = [(30, "питание 20 В (slim tip)"), (75, "RJ45"), (120, "USB")]
for py, lab in ports:
    b.append(r(TX(190), TY(py), 6*2.6, 12*2.6, "f", 'style="fill:#9aa3ab"'))
# pigtails to rear panel
b.append(r(TX(197), TY(0), 15*2.6, 195*2.6, "f", 'style="fill:#cfd5da"'))
rp = [(30, "XT30"), (75, "RJ45"), (120, "USB-A")]
for (py, lab), (_, plab) in zip(rp, ports):
    b.append(f'<path d="M{TX(196):.1f},{TY(py+6):.1f} C{TX(199):.1f},{TY(py+6):.1f} {TX(199):.1f},{TY(py+6):.1f} {TX(203):.1f},{TY(py+6):.1f}" stroke="{ACC}" stroke-width="3" fill="none"/>')
    b.append(r(TX(203), TY(py), 9*2.6, 12*2.6, "f", 'style="fill:#fff"'))
    b.append(t(TX(216), TY(py+8), lab, "t"))
    b.append(t(TX(13+150), TY(py+8), plab + " →", "s", "end").replace('class="s"', 'class="s" style="fill:#c8cdd2"'))
b.append(t(TX(204), TY(-12), "задняя панель лотка", "s", "middle"))
b.append(t(TX(204), TY(-5), "(стандарт для всех)", "s", "middle"))
b.append(dim_h(TX(0), TX(212), TY(195)+60, "длина лотка 210 (с панелью)"))
b.append(dim_h(TX(13), TX(195.9), TY(195)+30, "182.9"))
b.append(dim_v(TX(0)-30, TY(0), TY(195), "195"))
b.append(dim_v(TX(0)-10, TY(8), TY(187), "179"))
# coil states
cx0, cy0 = 760, 140
b.append(t(cx0, cy0-20, "Спиральные кабели между лотком и объединительной платой", "h2"))
for k, (state, L) in enumerate([("лоток в станции — кабели сжаты, лежат в канале", 70), ("лоток выдвинут на 150 мм — узел продолжает работать", 220)]):
    yy = cy0 + 30 + k*190
    b.append(t(cx0, yy, state, "t"))
    b.append(r(cx0, yy+15, 40, 120, "f", 'style="fill:#cfd5da"'))
    bx = cx0 + 40 + L*2.2
    for j, (col, lab) in enumerate([(INK, "20 В, 2×0.75 мм²"), ("#2f6db5", "Cat6 спираль"), ("#6b7a88", "USB 2.0 → сеть управления")]):
        b.append(coil(cx0+40, bx, yy+40+j*35, 10 if k == 0 else 7, 7 if k == 0 else 4, col, 1.6))
        if k == 0: b.append(t(bx+40, yy+44+j*35, lab, "s"))
    b.append(r(bx, yy+15, 22, 120, "f", 'style="fill:#a9d3b6"'))
    b.append(dim_h(cx0+40, bx, yy+155, f"{L} мм"))
notes = ["Почему спирали, а не пружинные катушки: в катушке контакт идёт через",
         "скользящие кольца — на 20 В × 3 А они греются, а гигабит через них",
         "теряет пакеты. Спираль — сплошной провод, ресурс десятки тысяч циклов.",
         "USB по спирали только 2.0 — его хватает: по нему идёт вторая, отдельная",
         "сеть управления (100 Мбит) и консоль узла, не трогая гигабит данных.",
         "",
         "Хвосты в лотке — под модель: штекер Lenovo slim tip / Dell / HP.",
         "ВАЖНО: Lenovo, Dell и HP опознают блок питания по ID-пину. Без него",
         "узел может ругаться при загрузке или снижать частоту процессора.",
         "Хвост питания берём от родного блока (отрезаем кабель) — ID-линия",
         "сохраняется. Это проверить на M600 первым делом.",
         "",
         "Материал лотка: PETG или ASA (PLA плывёт от тепла узла), либо сталь 1 мм.",
         "Передняя рамка: номер слота, два светодиода, ручка, защёлка."]
for i, n in enumerate(notes):
    b.append(t(760, 560 + i*20, n, "t" if n and not n.startswith("ВАЖНО") else "t").replace('class="t"', 'class="t"' + (f' style="fill:{ACC};font-weight:700"' if n.startswith("ВАЖНО") else "")))
W2, H2 = 1400, 980
s2 = svg(W2, H2, "".join(b) + frame(W2, H2, "лоток и кабели", 2))

# ---------------- Sheet 3: shelf top view, power & network, family ----------------
b = [t(30, 50, "Питание, сеть, управление и линейка PF-3 / PF-6 / PF-9", "h")]
qx, qy, Q = 50, 130, 1.15
QX = lambda mm: qx + mm*Q
QY = lambda mm: qy + mm*Q
b.append(t(qx, qy-38, "1U полка PF-9 — вид сверху (перед внизу)", "h2"))
b.append(r(QX(0), QY(0), 440*Q, 350*Q, "l"))
b.append(r(QX(10), QY(10), 127*Q, 250*Q, "f", 'style="fill:#ffe1b3"'))
b.append(t(QX(73), QY(120), "БП Mean Well", "t", "middle")); b.append(t(QX(73), QY(138), "RSP-750-48", "t", "middle"))
b.append(t(QX(73), QY(156), "48 В · 15.7 А · 753 Вт", "s", "middle")); b.append(t(QX(73), QY(172), "250 × 127 × 41", "m", "middle"))
b.append(r(QX(150), QY(10), 280*Q, 125*Q, "f", 'style="fill:#cfe0f5"'))
b.append(t(QX(290), QY(60), "Свитч ДАННЫХ 1 Гбит, 16 портов", "t", "middle"))
b.append(t(QX(290), QY(78), "9 узлов · аплинк · контроллер · 5 запас", "s", "middle"))
b.append(t(QX(290), QY(96), "лучше управляемый (VLAN для фермы)", "s", "middle"))
b.append(r(QX(260), QY(150), 170*Q, 60*Q, "f", 'style="fill:#e3d4f2"'))
b.append(t(QX(345), QY(174), "Свитч управления", "t", "middle"))
b.append(t(QX(345), QY(192), "16 × 100 Мбит, отдельная сеть", "s", "middle"))
b.append(r(QX(270), QY(225), 150*Q, 75*Q, "f", 'style="fill:#a9d3b6"'))
b.append(t(QX(345), QY(255), "Контроллер станции", "t", "middle"))
b.append(t(QX(345), QY(273), "RP2040 + W5500", "s", "middle"))
b.append(r(QX(290), QY(318), 70*Q, 26*Q, "f", 'style="fill:#20262b"'))
b.append(t(QX(325), QY(312), "OLED", "s", "middle"))
b.append(r(QX(150), QY(150), 100*Q, 60*Q, "f"))
b.append(t(QX(200), QY(176), "шина 48 В", "t", "middle")); b.append(t(QX(200), QY(194), "+ предохранитель", "s", "middle"))
b.append(t(QX(0), QY(0)-8, "↑ зад: вход 230 В (IEC), аплинк RJ45", "s"))
b.append(dim_h(QX(0), QX(440), QY(350)+22, "440"))
b.append(dim_v(QX(440)+16, QY(0), QY(350), "350"))
# block diagram
dx, dy = 640, 110
b.append(t(dx, dy-18, "Схема питания и управления (на слот)", "h2"))
def box(x, y, w, h, l1, l2="", fill=FILL):
    out = r(x, y, w, h, "f", f'style="fill:{fill}"') + t(x+w/2, y+h/2-(2 if l2 else -4), l1, "t", "middle")
    if l2: out += t(x+w/2, y+h/2+15, l2, "s", "middle")
    return out
def arrow(x1, y1, x2, y2, col=INK):
    return f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="{col}" stroke-width="1.6" marker-end="url(#ar)"/>'
b.append(box(dx, dy, 120, 50, "230 В AC"))
b.append(arrow(dx+120, dy+25, dx+160, dy+25))
b.append(box(dx+160, dy, 150, 50, "RSP-750-48", "48 В шина", "#ffe1b3"))
b.append(arrow(dx+235, dy+50, dx+235, dy+90))
b.append(r(dx+20, dy+90, 680, 150, "l", 'stroke-dasharray="6 4"'))
b.append(t(dx+30, dy+110, "плата слота × 9 (одинаковые, соединяются в цепочку: 48 В + I²C)", "s"))
b.append(box(dx+40, dy+125, 140, 56, "eFuse / hot-swap", "вкл/выкл, защита", "#fff"))
b.append(arrow(dx+180, dy+153, dx+210, dy+153))
b.append(box(dx+210, dy+125, 150, 56, "DC-DC 48→20 В", "≥ 5 А (100 Вт)", "#fff"))
b.append(arrow(dx+360, dy+153, dx+390, dy+153))
b.append(box(dx+390, dy+125, 120, 56, "INA226", "ток · ватты", "#fff"))
b.append(arrow(dx+510, dy+153, dx+540, dy+153))
b.append(box(dx+540, dy+125, 140, 56, "XT30 → спираль", "→ хвост → узел", "#fff"))
b.append(t(dx+40, dy+205, "USB 2.0 со спирали → хаб на плате слота:", "s"))
b.append(box(dx+290, dy+190, 150, 40, "USB-Ethernet 100M", "", "#e3d4f2"))
b.append(box(dx+450, dy+190, 120, 40, "USB-UART", "", "#e3d4f2"))
b.append(t(dx+580, dy+205, "→ свитч упр.", "s"))
b.append(t(dx+580, dy+221, "→ консоль", "s"))
b.append(box(dx+250, dy+270, 220, 56, "Контроллер станции", "RP2040 + W5500", "#a9d3b6"))
b.append(arrow(dx+360, dy+270, dx+360, dy+240, ACC))
b.append(t(dx+370, dy+258, "I²C: вкл/выкл слота, ток, температура", "s"))
b.append(arrow(dx+470, dy+298, dx+560, dy+298, ACC))
b.append(box(dx+560, dy+270, 140, 56, "pf-registry", "API станции", "#cfe0f5"))
b.append(t(dx+250, dy+350, "Контроллер также: ШИМ вентиляторов, датчики температуры,", "s"))
b.append(t(dx+250, dy+366, "DC_OK и удалённое вкл/выкл БП, OLED и светодиоды слотов.", "s"))
b.append(t(dx+250, dy+382, "В панели: ватты по узлам, «перезапустить по питанию» и консоль узла.", "s"))
# power budget
b.append(t(dx, dy+420, "Бюджет питания PF-9", "h2"))
rows = [("9 узлов × 65 Вт (пик, все разом)", "585 Вт"), ("вентиляторы, свитч, контроллер", "~25 Вт"),
        ("DC-DC потери ~8%", "~50 Вт"), ("итого пик", "~660 Вт из 753"), ("обычный простой: 9 × ~10 Вт", "~130 Вт")]
for i, (a, v) in enumerate(rows):
    b.append(t(dx, dy+446+i*20, a, "t")); b.append(t(dx+420, dy+446+i*20, v, "m" if i != 3 else "h2", "end"))
# family
fy = 720
b.append(t(50, fy, "Линейка: одна и та же плата слота, лотки и кабели — разные корпуса", "h2"))
fam = [("PF-3", "настольная, горизонтально", "3 узла лёжа друг над другом", "LRS-350-48 (350 Вт) в основании", "8 портов", "~260 × 320 × 210"),
       ("PF-6", "настольная, вертикально", "6 узлов на ребре, как книги", "RSP-750-48 в основании", "8–16 портов", "~300 × 350 × 250"),
       ("PF-9", "19&quot; стойка 6U", "9 узлов на ребре", "RSP-750-48 в полке 1U", "16 портов", "482.6 × 350 × 266.7")]
hdr = ["Модель", "Корпус", "Узлы", "Питание", "Свитч", "Габарит Ш×Г×В"]
cols = [50, 140, 360, 610, 900, 1040]
for c, h in zip(cols, hdr):
    b.append(t(c, fy+34, h, "s"))
b.append(f'<line x1="50" y1="{fy+42}" x2="1340" y2="{fy+42}" class="d"/>')
for i, row in enumerate(fam):
    for c, v in zip(cols, row):
        b.append(t(c, fy+66+i*30, v, "h2" if c == 50 else "t"))
# PF-3 & PF-6 mini sketches
sk = fy + 170
b.append(t(50, sk, "Эскизы спереди (масштаб 1:4)", "s"))
k = 0.55
px, py = 60, sk + 20
b.append(r(px, py, 260*k, 210*k, "l"))
for i in range(3):
    b.append(r(px+8, py+8+i*45*k, (260-16)*k, 40*k, "f", 'style="fill:#dde2e6"'))
    b.append(r(px+12, py+12+i*45*k, 16, 16, "f", f'style="fill:{ACC}"'))
b.append(r(px, py+(210-60)*k, 260*k, 60*k, "f", 'style="fill:#e2e6ea"'))
b.append(t(px+260*k/2, py+210*k+16, "PF-3", "h2", "middle"))
px = 300
b.append(r(px, py, 300*k, 250*k, "l"))
for i in range(6):
    b.append(r(px+12+i*45*k, py+8, 40*k, 190*k, "f", 'style="fill:#dde2e6"'))
    b.append(r(px+14+i*45*k, py+12, 40*k-4, 12, "f", f'style="fill:{ACC}"'))
b.append(r(px, py+(250-45)*k, 300*k, 45*k, "f", 'style="fill:#e2e6ea"'))
b.append(t(px+300*k/2, py+250*k+16, "PF-6", "h2", "middle"))
b.append(t(560, sk+60, "Несколько станций соединяются аплинками в один свитч/роутер —", "t"))
b.append(t(560, sk+80, "для pf-registry это просто больше узлов. Контроллер каждой станции", "t"))
b.append(t(560, sk+100, "регистрируется как отдельное устройство с API питания слотов.", "t"))
W3, H3 = 1400, 1100
s3 = svg(W3, H3, "".join(b) + frame(W3, H3, "питание, сеть, линейка", 3))

# The drawings are authored in Russian (ru/); i18n.py makes the English ones next to this file.
import os
os.makedirs("ru", exist_ok=True)
for name, s in [("sheet1-pf9.svg", s1), ("sheet2-tray.svg", s2), ("sheet3-power-family.svg", s3)]:
    open(os.path.join("ru", name), "w").write(s)
print("ok: ru/*.svg; now run: python3 i18n.py")
