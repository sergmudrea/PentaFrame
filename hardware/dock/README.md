# PENTAFRAME PF dock station

**English** · [Русский](../../docs/ru/dock.md)

A station where old Tiny PCs slide in on swappable trays and immediately get power, two networks and power control. Nodes stay connected even with a tray pulled out.

Drawings (dimensions in mm; `gen.py` draws them in Russian into `ru/`, `i18n.py` makes these English ones). Russian sheets: [ru/](ru/).

| Sheet | What it shows |
|---|---|
| [sheet1-pf9](sheet1-pf9.png) | PF-9: front view, side section, key decisions |
| [sheet2-tray](sheet2-tray.png) | M600 tray, back panel, coiled cables in both positions |
| [sheet3-power-family](sheet3-power-family.png) | 1U shelf from above, power and control scheme, power budget, PF-3/6/9 line |
| [sheet4-pf3-pf6](sheet4-pf3-pf6.png) | PF-3 and PF-6: front views and side sections with dimensions |
| [sheet5-wiring](sheet5-wiring.png) | How the station is wired: supply, 48 V bus, slot boards, nodes, controller, both switches |

Electrical schematics (KiCad 7) are in [kicad/](kicad/): the [slot board](kicad/slot-board.pdf) and the [station controller](kicad/controller.pdf), with their BOMs.

## Reference dimensions

| Model | W × D × H, mm | Power |
|---|---|---|
| Lenovo ThinkCentre M600 / M700 / M900 Tiny | 179 × 182.9 × 34.5 | 20 V, 65 W, slim tip |

M600 dimensions are from Lenovo's specification (PSREF). Dell OptiPlex Micro and HP EliteDesk Mini are similar (~180 × 180 × 35), but **measure every model with calipers before printing a tray**.

## The line

| Model | Enclosure | Nodes | Power | Data switch | Size W×D×H |
|---|---|---|---|---|---|
| **PF-3** | desktop, horizontal | 3 stacked flat | Mean Well LRS-350-48 | 8 ports | ~260 × 320 × 210 |
| **PF-6** | desktop, vertical | 6 on edge, like books | Mean Well RSP-750-48 | 8–16 ports | ~300 × 350 × 280 |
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

Each slot has its own DC-DC, so a slot can be switched, measured and power-cycled on its own — server-style power management: watts per node in the panel, a "power-cycle" button and the node's console.

### Why 48 V

48 V runs only on the bus inside the station. No node ever sees it: the DC-DC on its slot steps it down to the node's own voltage, the one printed on its original adapter (20 V for a Lenovo Tiny, 19–20 V for most laptops).

- **Less current.** PF-9 peaks at ~600 W: ~12 A at 48 V, ~25 A at 24 V, ~30 A at 20 V. Half the current means thinner bus bars and wires, smaller connectors and fuses, and a quarter of the heat lost in them (losses grow with the square of the current).
- **Headroom for a plain buck converter.** From 48 V a simple step-down DC-DC makes any output from 5 to 36 V with a wide margin, so one slot board serves 19, 20 and 23 V nodes. From 24 V there are only 1–4 V of headroom: at load or when the supply sags this is on the edge, and 23 V needs a dearer buck-boost.
- **Still safe low voltage.** 48 V DC is below the 60 V limit of safety extra-low voltage (SELV): touch-safe, no mains rules for the bus.
- **A standard.** Telecom and PoE run on 48 V, so industrial 48 V supplies (Mean Well RSP, HRP, UHP) are cheap, reliable and have DC_OK and remote on/off.
- **One supply instead of nine adapters:** fewer parts that fail, one place to measure and switch.

Why not 24 V: it works for a small PF-3 (3 × 65 W ≈ 200 W, ~8 A), but for PF-9 it doubles the current and leaves the converters no headroom.

### Designing the rack: what to account for

**Step-down converters (DC-DC 48 → node voltage)**

- **Output voltage per slot.** Take the voltage from the node's original adapter. Make it adjustable (a trimmer or a feedback resistor set per tray) or fixed per tray type; never one voltage for all nodes.
- **Current with margin.** Rate each converter at ≥1.3 × the node's adapter current: a 65 W Tiny at 20 V draws 3.25 A, so ≥5 A; a 90 W laptop at 20 V draws 4.5 A, so ≥6 A.
- **Efficiency and heat.** Use synchronous buck modules with ≥92% efficiency at the typical load. At 8% loss nine slots make ~50 W of heat: the converters need airflow or a heatsink plate, and must not sit in the hot exhaust of the nodes.
- **Input range.** The converter's maximum input must be well above 48 V (≥60 V, better 75–80 V) to survive spikes when loads switch off.
- **Soft start and inrush.** Laptops and Tinys have big input capacitors. The eFuse (or hot-swap controller) on each slot limits inrush, so plugging a tray in does not trip the bus or spark the connector.
- **Protection on the output:** over-voltage (a failed converter must not put 48 V into a node: OVP or a crowbar), over-current, reverse polarity, short circuit.
- **Lenovo ID pin and laptop "smart" adapters.** Lenovo slim-tip and Dell/HP adapters tell the computer how many watts they can give through a third pin. Without it the node may throttle or refuse to charge. The slot board must emulate the ID (a resistor or a 1-Wire chip, per brand), or the tail cable must carry it. Check every node type on a bench supply first.
- **USB-C PD nodes** (new laptops, Raspberry Pi 5) need a PD source controller on the slot instead of a plain DC output.

**The 48 V bus**

- Copper bars or wires sized for the full current plus 25%, short runs, star or ladder feed so the far slots do not sag.
- A fuse or breaker per slot on the bus side and a main fuse after the supply.
- Bulk capacitors on the bus near the slots; a TVS diode against spikes.
- Ground: one reference point; separate the 48 V return from the signal ground of the controller and the networks.

**Supply**

- Size it for the peak of all nodes plus losses plus ~15% reserve (see the budget below). Use DC_OK and remote on/off from the controller.
- Several supplies in parallel only with current sharing (models that support it) or OR-ing diodes.

**Heat and airflow**

- One direction: cold air in at the front, hot out at the back. Converters and the supply out of the nodes' exhaust.
- Temperature sensors at the converter boards and the exhaust; the controller slows down or switches off slots when it is too hot.

**Measurement and control**

- A current/power sensor (INA226) per slot after the converter, so the panel shows real watts per node.
- Each slot switched on its own; a node that hangs gets a power-cycle from the panel.

**Safety**

- The mains side (230 V) of the supply closed and earthed; only 48 V and below inside the trays.
- Connectors that cannot be plugged the wrong way (keyed, XT30/XT60) and are rated for the slot current.

Slot boards are identical and daisy-chained: PF-3 has 3 boards, PF-9 has 9.

### PF-9 power budget

| Consumer | Power |
|---|---|
| 9 nodes × 65 W (peak, all at once) | 585 W |
| fans, switches, controller | ~25 W |
| DC-DC losses (~8%) | ~50 W |
| **total peak** | **~660 W of 753** |
| typical idle: 9 × ~10 W | ~130 W |

## Electrical schematics (KiCad)

| Board | What is on it | Files |
|---|---|---|
| **Slot board**, one per node | 48 V in/out (XT30, daisy chain), fuse and TVS; **LTC4364** surge stopper with ideal diode and on/off (current limit ~3.3 A, output clamp ~55 V); **TPS54560B** 48 → 20 V 5 A buck, voltage set by a trimmer (18.9–20.5 V); **INA226** volts/amps/watts; SMBJ24A clamp on the node side; ID-pin header; its own 3.3 V (**LM5164**, before the switch, so management stays up with the node off); **PCA9555** for on/off, LEDs, tray switch, faults; **LAN9512** USB hub + 100 Mbit Ethernet and **CH340C** console on the node's USB | [pdf](kicad/slot-board.pdf), [kicad_sch](kicad/slot-board.kicad_sch), [BOM](kicad/slot-board-bom.csv) |
| **Station controller** | **RP2040** + flash + USB-C; **W5500** Ethernet for pf-registry; **2 × TCA9548A**: an I²C channel per slot, so every slot board is identical; **2 × CD74HC4067**: any slot's console; 4 PWM fans with tachometers; the supply's DC_OK and remote on/off through an optocoupler; OLED; 1-Wire temperature sensors; 12 V and 3.3 V from the bus | [pdf](kicad/controller.pdf), [kicad_sch](kicad/controller.kicad_sch), [BOM](kicad/controller-bom.csv) |

The schematics are written by Python (`kicad/slot_board.py`, `kicad/controller.py` through `kicad/schgen.py`): parts come from KiCad's own libraries, every pin carries its net label or a no-connect flag, and `kicad/netcheck.py` confirms that no net is left with one pin. A change is a line in the script, not a redraw.

**Status: v0.1, for review, not laid out yet.** Before the PCB, on the bench:
- the LTC4364 wiring against its typical application, and its timer and limits;
- the TPS54560B compensation (R13, C11, C12) for the final inductor and capacitors;
- the LM5164 on-time resistors (RON) for each output;
- the LAN9512 and W5500 PHY networks against the Microchip and WIZnet reference designs, and the MagJack LED pins;
- the ID resistor for each node brand (measure the original adapter);
- the Mean Well remote on/off logic and pins on CN100.

## Next

1. Test the M600 on a tail with the ID pin at 20 V from a bench supply.
2. Print one tray; test the fit and the coiled cables' endurance.
3. Check the schematics on the bench (the list above), then lay out the slot board and the controller in KiCad.
4. Controller firmware and the power API in pf-registry.
5. The PF-3 enclosure as the first desktop prototype.
