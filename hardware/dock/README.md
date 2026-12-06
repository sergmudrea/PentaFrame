# PENTAFRAME PF dock station

**English** · [Русский](../../docs/ru/dock.md)

A station where old Tiny PCs slide in on swappable trays and immediately get power, two networks and power control. Nodes stay connected even with a tray pulled out.

Drawings (dimensions in mm; `gen.py` draws them in Russian into `ru/`, `i18n.py` makes these English ones). Russian sheets: [ru/](ru/).

| Sheet | What it shows |
|---|---|
| [sheet1-pf9](sheet1-pf9.png) | PF-9: front view, side section, key decisions |
| [sheet2-tray](sheet2-tray.png) | M600 tray, back panel, coiled cables in both positions |
| [sheet3-power-family](sheet3-power-family.png) | 1U shelf from above, power and control scheme, power budget, PF-3/6/9 line |

## Reference dimensions

| Model | W × D × H, mm | Power |
|---|---|---|
| Lenovo ThinkCentre M600 / M700 / M900 Tiny | 179 × 182.9 × 34.5 | 20 V, 65 W, slim tip |

M600 dimensions are from Lenovo's specification (PSREF). Dell OptiPlex Micro and HP EliteDesk Mini are similar (~180 × 180 × 35), but **measure every model with calipers before printing a tray**.

## The line

| Model | Enclosure | Nodes | Power | Data switch | Size W×D×H |
|---|---|---|---|---|---|
| **PF-3** | desktop, horizontal | 3 stacked flat | Mean Well LRS-350-48 | 8 ports | ~260 × 320 × 210 |
| **PF-6** | desktop, vertical | 6 on edge, like books | Mean Well RSP-750-48 | 8–16 ports | ~300 × 350 × 250 |
| **PF-9** | 19" rack, 6U | 9 on edge | Mean Well RSP-750-48 in a 1U shelf | 16 ports | 482.6 × 350 × 266.7 |

All three share the same trays, cables and slot boards; only the enclosure differs.

## PF-9 layout

- **Bottom 5U — node bay.** A node stands on edge (34.5 mm), tray 40 mm, pitch 45 mm. 9 × 45 = 405 mm of the 440 mm inner width.
- **Top 1U — service shelf:** 48 V supply at the back left, data switch at the back right, management switch and the 48 V bus in the middle, controller with an OLED screen at the front.
- **Depth 350 mm:** tray 210 → coiled-cable zone 70 → backplane → 120 mm fans on the back wall.
- **Airflow** front to back, like the Tiny PCs themselves. Fans are PWM-controlled by the controller from temperature.
- **Weight** about 18 kg with nodes, so rear supports are needed in a rack.

## Tray

- One per model: 3D-printed in PETG or ASA (PLA creeps with heat), or 1 mm steel.
- Front: slot number, two LEDs (power, and status from pf-registry), handle, latch.
- Inside: short tails from the node's ports to the tray's **back panel**. The back panel is the same for every model: **XT30** (20 V), **RJ45**, **USB-A**.
- Slides out 150 mm on telescopic rails.

### Coiled cables

Three coiled cables run from the tray's back panel to the backplane. In the station they are compressed to 70 mm; with the tray out they stretch to ~220 mm and the node keeps running.

| Cable | Carries |
|---|---|
| 20 V, 2 × 0.75 mm² | node power |
| Cat6 | 1 Gbit data network |
| USB 2.0 | management network and console |

Spring reels do not work here: current goes through slip rings, which heat up at 20 V × 3 A, and gigabit Ethernet loses packets through them. A coil is solid wire with tens of thousands of cycles of life.

> **Check first on the M600:** Lenovo, Dell and HP recognise the power supply by an ID pin in the plug. Without it a node may complain at boot or throttle its CPU. So the power tail in the tray is made from the original supply's cable, keeping the ID line.

## Two physical networks

| Network | Through | Speed | For |
|---|---|---|---|
| **Data** | the node's built-in NIC → data switch | 1 Gbit | cluster traffic, services, storage |
| **Management** | USB 2.0 → USB-Ethernet on the slot board → management switch | 100 Mbit | heartbeats, pf-agent, SSH, updates, monitoring |

- Service traffic does not take gigabit from data, and no 10 Gbit upgrade is needed.
- If the built-in NIC dies, the node is still reachable over the management network.
- The same USB line carries a **USB-UART**: the node's console goes to the station controller, reachable even if the node's network never came up.

## Power and control

```
230 V → RSP-750-48 → 48 V bus → slot board × 9:
          eFuse (on/off, protection) → DC-DC 48→20 V ≥5 A → INA226 (current, watts) → XT30 → coil → node
          USB hub: USB-Ethernet 100M (management) + USB-UART (console)
station controller (RP2040 + W5500):
          I²C to every slot board, fan PWM, temperature sensors,
          supply DC_OK and remote on/off, OLED, slot LEDs, API for pf-registry
```

Why a 48 V bus instead of 20 V: 2.4 times less current on the bus, and one industrial 48 V supply is cheaper and more reliable than nine laptop adapters. Each slot has its own DC-DC, so a slot can be switched, measured and power-cycled on its own — server-style power management: watts per node in the panel, a "power-cycle" button and the node's console.

Slot boards are identical and daisy-chained: PF-3 has 3 boards, PF-9 has 9.

### PF-9 power budget

| Consumer | Power |
|---|---|
| 9 nodes × 65 W (peak, all at once) | 585 W |
| fans, switches, controller | ~25 W |
| DC-DC losses (~8%) | ~50 W |
| **total peak** | **~660 W of 753** |
| typical idle: 9 × ~10 W | ~130 W |

## Next

1. Test the M600 on a tail with the ID pin at 20 V from a bench supply.
2. Print one tray; test the fit and the coiled cables' endurance.
3. Lay out the slot board (KiCad): eFuse, DC-DC, INA226, USB hub, USB-Ethernet, USB-UART.
4. Controller firmware and the power API in pf-registry.
5. The PF-3 enclosure as the first desktop prototype.
