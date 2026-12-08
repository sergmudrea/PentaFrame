#!/usr/bin/env python3
"""PF slot board, one per node: 48 V bus in/out, surge stopper with on/off, 48 V → node voltage
(20 V default, trimmable), current/power meter, its own 3.3 V, USB hub with 100 Mbit
management Ethernet and a USB-UART console, all on the controller's I²C.

    python3 slot_board.py      → slot-board.kicad_sch, slot-board-bom.csv
"""
import os
from schgen import Sheet

HERE = os.path.dirname(os.path.abspath(__file__))
R0603, C0603, C0805, C1210 = "Resistor_SMD:R_0603_1608Metric", "Capacitor_SMD:C_0603_1608Metric", "Capacitor_SMD:C_0805_2012Metric", "Capacitor_SMD:C_1210_3225Metric"
R2512, LED = "Resistor_SMD:R_2512_6332Metric", "LED_SMD:LED_0603_1608Metric"

s = Sheet("PF slot board", "slot-board", comment="One per node. 48 V bus -> node voltage, switch, meter, management network, console")


def R(ref, val, a, b, fp=R0603, note="", dnp=False):
    s.part(ref, "Device:R", val, {"#1": a, "#2": b}, fp, note=note, dnp=dnp)


def C(ref, val, a, b, fp=C0603, note=""):
    s.part(ref, "Device:C", val, {"#1": a, "#2": b}, fp, note=note)


# ---- 48 V bus in and out (slot boards are daisy-chained) ----
s.block('48 V bus in and out (slot boards are daisy-chained)')
s.part("J1", "Connector_Generic:Conn_01x02", "XT30 male: 48 V bus in", {"Pin_1": "+48V_BUS", "Pin_2": "GND"}, "Connector_AMASS:AMASS_XT30PW-M_1x02_P2.50mm_Horizontal")
s.part("J2", "Connector_Generic:Conn_01x02", "XT30 female: 48 V bus on to the next slot", {"Pin_1": "+48V_BUS", "Pin_2": "GND"}, "Connector_AMASS:AMASS_XT30PW-F_1x02_P2.50mm_Horizontal")
s.part("F1", "Device:Fuse", "5 A slow, 63 V", {"#1": "+48V_BUS", "#2": "+48V_F"}, "Fuse:Fuse_2920_7451Metric", note="Also the crowbar fuse: blows if the converter fails short and D3 clamps")
s.part("D1", "Device:D_TVS", "SMBJ58CA", {"A1": "+48V_F", "A2": "GND"}, "Diode_SMD:D_SMB")
s.part("C1", "Device:C_Polarized", "47u 100V", {"#1": "+48V_F", "#2": "GND"}, "Capacitor_SMD:CP_Elec_10x10.5")
C("C2", "2u2 100V X7R", "+48V_F", "GND", C1210)

# ---- Surge stopper + ideal diode + on/off: LTC4364 ----
s.block('Surge stopper + ideal diode + on/off: LTC4364')
# Q1 passes and limits (HGATE), Q2 blocks reverse current (DGATE); RS1 sets the current limit
# (50 mV / 15 mΩ ≈ 3.3 A at 48 V ≈ 160 W). The output is clamped at ~55 V for the buck (60 V part).
s.part(
    "U1",
    "Power_Management:LTC4364CDE",
    "LTC4364CDE-2",
    {
        "VCC": "+48V_F",
        "GATE": "HGATE",
        "SOURCE": "SRC",
        "DGATE": "DGATE",
        "SENSE": "SNS",
        "OUT": "+48V_SW",
        "~{SHDN}": "SLOT_EN",
        "UV": "UV_DIV",
        "OV": "OV_DIV",
        "FB": "FB_CLAMP",
        "TMR": "TMR",
        "~{FLT}": "PWR_FLT_N",
        "ENOUT": "PWR_GOOD",
        "GND": "GND",
    },
    note="-2: latches off after a fault; the controller retries by toggling SLOT_EN. Check the typical application before layout",
)
s.part("Q1", "Transistor_FET:CSD19531Q5A", "CSD19531Q5A 100V", {"D": "+48V_F", "G": "HGATE", "S": "SRC"})
s.part("Q2", "Transistor_FET:CSD19531Q5A", "CSD19531Q5A 100V", {"S": "SRC", "G": "DGATE", "D": "SNS"})
R("RS1", "15m 1W", "SNS", "+48V_SW", R2512, note="Current limit ~3.3 A")
R("R1", "499k", "+48V_F", "UV_DIV")
R("R2", "16k9", "UV_DIV", "GND", note="Under-voltage: on above ~38 V")
R("R3", "499k", "+48V_F", "OV_DIV")
R("R4", "11k8", "OV_DIV", "GND", note="Over-voltage: input above ~54 V")
R("R5", "499k", "+48V_SW", "FB_CLAMP")
R("R6", "11k5", "FB_CLAMP", "GND", note="Output clamp ~55 V")
C("C3", "100n", "TMR", "GND", note="Fault timer")
R("R7", "100k", "+3V3", "SLOT_EN", note="Slot on by default: nodes run even without the controller")
R("R8", "10k", "+3V3", "PWR_FLT_N")
R("R9", "10k", "+3V3", "PWR_GOOD")

# ---- 48 V -> node voltage: TPS54560B, 5 A, ~300 kHz ----
s.block('48 V -> node voltage: TPS54560B, 5 A, ~300 kHz')
s.part(
    "U2",
    "Regulator_Switching:TPS54560BDDA",
    "TPS54560B",
    {"VIN": "+48V_SW", "EN": "EN_BUCK", "RT/CLK": "RT", "FB": "FB_BUCK", "COMP": "COMP", "BOOT": "BOOT", "SW": "SW", "GND": "GND"},
    note="Input stays below 60 V: U1 clamps it at ~55 V",
)
C("C4", "2u2 100V X7R", "+48V_SW", "GND", C1210)
C("C5", "2u2 100V X7R", "+48V_SW", "GND", C1210)
R("R10", "470k", "+48V_SW", "EN_BUCK")
R("R11", "16k2", "EN_BUCK", "GND", note="Buck starts above ~36 V")
R("R12", "324k", "RT", "GND", note="~300 kHz (RT = 101756 / f^1.008)")
C("C6", "100n", "BOOT", "SW")
s.part("D2", "Device:D_Schottky", "V10P10 (100 V 10 A)", {"K": "SW", "A": "GND"}, "Diode_SMD:D_SMC")
s.part("L1", "Device:L", "27u 8A", {"#1": "SW", "#2": "VOUT_RAW"}, "Inductor_SMD:L_Bourns_SRP1245A")
C("C7", "22u 35V X7R", "VOUT_RAW", "GND", C1210)
C("C8", "22u 35V X7R", "VOUT_RAW", "GND", C1210)
C("C9", "22u 35V X7R", "VOUT_RAW", "GND", C1210)
s.part("C10", "Device:C_Polarized", "220u 35V polymer", {"#1": "VOUT_RAW", "#2": "GND"}, "Capacitor_SMD:CP_Elec_8x10.5")
R("R13", "11k", "COMP", "COMP_RC", note="Compensation: tune on the bench for the final L and C")
C("C11", "4n7", "COMP_RC", "GND")
C("C12", "47p", "COMP", "GND")
# Vout = 0.8 V x (1 + (R14 + RV1) / R15) = 18.9 ... 20.5 V: set it to the node's own adapter voltage.
R("R14", "226k", "VOUT_RAW", "FB_MID")
s.part("RV1", "Device:R_Potentiometer_Trim", "20k trim", {"#1": "FB_MID", "#2": "FB_BUCK", "#3": "FB_BUCK"}, "Potentiometer_SMD:Potentiometer_Bourns_3224W_Vertical", note="Set to the node's adapter voltage (20 V Lenovo Tiny)")
R("R15", "10k", "FB_BUCK", "GND")

# ---- Node power: meter, clamp, connector, ID pin ----
s.block('Node power: meter, clamp, connector, ID pin')
R("RS2", "10m 1W", "VOUT_RAW", "VOUT_NODE", R2512, note="INA226 shunt: 8 A full scale")
s.part(
    "U3",
    "Sensor_Energy:INA226",
    "INA226",
    {"Vin+": "VOUT_RAW", "Vin-": "VOUT_NODE", "Vbus": "VOUT_NODE", "VS": "+3V3", "GND": "GND", "SDA": "SDA", "SCL": "SCL", "A0": "GND", "A1": "GND", "~{Alert}": "INA_ALERT_N"},
    note="Address 0x40: every slot has its own I2C channel on the controller",
)
C("C13", "100n", "+3V3", "GND")
R("R16", "10k", "+3V3", "INA_ALERT_N")
s.part("D3", "Device:D_TVS", "SMBJ24A", {"A1": "GND", "A2": "VOUT_NODE"}, "Diode_SMD:D_SMB", note="Over-voltage clamp of the node side")
s.part("J3", "Connector_Generic:Conn_01x02", "XT30 female: node power (coiled cable)", {"Pin_1": "VOUT_NODE", "Pin_2": "GND"}, "Connector_AMASS:AMASS_XT30PW-F_1x02_P2.50mm_Horizontal")
s.part("J4", "Connector_Generic:Conn_01x03", "Node ID pin", {"Pin_1": "VOUT_NODE", "Pin_2": "NODE_ID", "Pin_3": "GND"}, "Connector_JST:JST_PH_B3B-PH-K_1x03_P2.00mm_Vertical")
R("R17", "per brand", "NODE_ID", "GND", dnp=True, note="Adapter ID emulation (Lenovo slim tip, Dell, HP): measure the original adapter first")

# ---- The slot's own 3.3 V from the bus (before the switch: management stays up with the node off) ----
s.block("The slot's own 3.3 V from the bus (before the switch: management stays up with the node off)")
s.part(
    "U4",
    "Regulator_Switching:LM5164DDA",
    "LM5164",
    {"VIN": "+48V_F", "EN/UVLO": "EN_3V3", "RON": "RON", "FB": "FB_3V3", "BST": "BST3", "SW": "SW3", "GND": "GND", "EP": "GND", "PGOOD": "NC"},
)
C("C14", "1u 100V", "+48V_F", "GND", C1210)
R("R18", "1M", "+48V_F", "EN_3V3")
R("R19", "52k3", "EN_3V3", "GND", note="On above ~30 V")
R("R20", "301k", "+48V_F", "RON", note="On-time: ~300 kHz at 48 V in (check the datasheet table)")
C("C15", "2n2", "BST3", "SW3")
s.part("L2", "Device:L", "47u 1A", {"#1": "SW3", "#2": "+3V3"}, "Inductor_SMD:L_Bourns_SRP1245A")
R("R21", "174k", "+3V3", "FB_3V3")
R("R22", "100k", "FB_3V3", "GND", note="1.2 V x (1 + 174/100) = 3.29 V")
C("C16", "22u 10V", "+3V3", "GND", C0805)
C("C17", "100n", "+3V3", "GND")

# ---- I/O expander: switch, LEDs, tray switch, faults ----
s.block('I/O expander: switch, LEDs, tray switch, faults')
s.part(
    "U5",
    "Interface_Expansion:PCA9555D",
    "PCA9555D",
    {
        "VDD": "+3V3",
        "VSS": "GND",
        "A0": "GND",
        "A1": "GND",
        "A2": "GND",
        "SDA": "SDA",
        "SCL": "SCL",
        "~{INT}": "INT_N",
        "IO0_0": "SLOT_EN",
        "IO0_1": "PWR_GOOD",
        "IO0_2": "PWR_FLT_N",
        "IO0_3": "LED_PWR_N",
        "IO0_4": "LED_STAT_N",
        "IO0_5": "HUB_RST_N",
        "IO0_6": "NODE_USB_ON",
        "IO0_7": "TRAY_IN_N",
        "IO1_0": "INA_ALERT_N",
    },
    note="Address 0x20. IO1_1..7 spare",
)
C("C18", "100n", "+3V3", "GND")
R("R23", "10k", "+3V3", "INT_N")
R("R24", "4k7", "+3V3", "SDA")
R("R25", "4k7", "+3V3", "SCL")
R("R26", "330", "+3V3", "LED_PWR_A")
R("R27", "330", "+3V3", "LED_STAT_A")
R("R28", "10k", "+3V3", "TRAY_IN_N")
s.part(
    "J5",
    "Connector_Generic:Conn_01x06",
    "Tray front: 2 LEDs, tray switch",
    {"Pin_1": "LED_PWR_A", "Pin_2": "LED_PWR_N", "Pin_3": "LED_STAT_A", "Pin_4": "LED_STAT_N", "Pin_5": "TRAY_IN_N", "Pin_6": "GND"},
    "Connector_JST:JST_PH_B6B-PH-K_1x06_P2.00mm_Vertical",
)

# ---- Management: the node's USB -> hub with 100 Mbit Ethernet (LAN9512) + console (CH340C) ----
s.block("Management: the node's USB -> hub with 100 Mbit Ethernet (LAN9512) + console (CH340C)")
s.part(
    "J6",
    "Connector:USB_B",
    "USB-B: from the node (coiled cable)",
    {"VBUS": "NODE_VBUS", "D-": "USB_DN", "D+": "USB_DP", "GND": "GND", "Shield": "CHASSIS"},
    "Connector_USB:USB_B_OST_USB-B1HSxx_Horizontal",
)
R("R29", "10k", "NODE_VBUS", "NODE_USB_ON")
R("R30", "20k", "NODE_USB_ON", "GND", note="Node's 5 V -> 3.3 V: the node is up")
s.part(
    "U6",
    "Interface_Ethernet:LAN9512",
    "LAN9512",
    {
        "USBDP0": "USB_DP",
        "USBDM0": "USB_DN",
        "USBDP2": "USB2_DP",
        "USBDM2": "USB2_DN",
        "VDD33A": "+3V3",
        "VDD33IO": "+3V3",
        "VDD18CORE": "VDD18",
        "VDD18ETHPLL": "VDD18",
        "VDD18USBPLL": "VDD18",
        "VBUS_DET": "NODE_USB_ON",
        "~{RESET}": "HUB_RST_N",
        "TEST1": "GND",
        "TEST2": "GND",
        "TEST3": "GND",
        "TEST4": "GND",
        "EXRES": "EXRES",
        "USBRBIAS": "USBRBIAS",
        "XI": "XI",
        "XO": "XO",
        "AUTOMDIX_EN": "+3V3",
        "CLK24_EN": "GND",
        "~{LNKA_LED}/GPIO1": "ETH_LED_LNK",
        "~{SPD_LED}/GPIO2": "ETH_LED_SPD",
        "TXP": "ETH_TXP",
        "TXN": "ETH_TXN",
        "RXP": "ETH_RXP",
        "RXN": "ETH_RXN",
        "~{TRST}": "GND",
        "GND": "GND",
    },
    note="USB hub + 10/100 Ethernet; port 3 spare. Follow Microchip's LAN9512 reference design for layout",
)
R("R31", "10k", "+3V3", "HUB_RST_N")
C("C19", "100n", "HUB_RST_N", "GND")
R("R32", "12k4 1%", "EXRES", "GND")
R("R33", "12k 1%", "USBRBIAS", "GND")
s.part("Y1", "Device:Crystal_GND24", "25 MHz", {"#1": "XI", "#3": "XO", "#2": "GND", "#4": "GND"}, "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm")
C("C20", "18p", "XI", "GND")
C("C21", "18p", "XO", "GND")
C("C22", "4u7", "VDD18", "GND", C0805)
C("C23", "100n", "VDD18", "GND")
for i in range(24, 30):
    C(f"C{i}", "100n", "+3V3", "GND", note="One at each VDD33 pin of U6")
for i, n in enumerate(["ETH_TXP", "ETH_TXN", "ETH_RXP", "ETH_RXN"]):
    R(f"R{34 + i}", "49R9 1%", n, "ETH_CT")
s.part(
    "J7",
    "Connector:RJ45_Hanrun_HR911105A_Horizontal",
    "RJ45 MagJack: management network",
    {"TD+": "ETH_TXP", "TD-": "ETH_TXN", "RD+": "ETH_RXP", "RD-": "ETH_RXN", "TCT": "ETH_CT", "RCT": "ETH_CT", "#8": "GND", "#9": "ETH_LEDA_Y", "#10": "ETH_LED_LNK", "#11": "ETH_LEDA_G", "#12": "ETH_LED_SPD", "#SH": "CHASSIS"},
    note="LED pin order: check the HR911105A datasheet",
)
R("R38", "10R", "+3V3", "ETH_CT", note="Centre taps (current-mode PHY)")
C("C30", "100n", "ETH_CT", "GND")
R("R39", "330", "+3V3", "ETH_LEDA_Y")
R("R40", "330", "+3V3", "ETH_LEDA_G")
R("R41", "1M", "CHASSIS", "GND")
C("C31", "4n7 2kV", "CHASSIS", "GND", C1210)
s.part(
    "U7",
    "Interface_USB:CH340C",
    "CH340C",
    {"VCC": "+3V3", "V3": "+3V3", "GND": "GND", "UD+": "USB2_DP", "UD-": "USB2_DN", "TXD": "CON_RX", "RXD": "CON_TX", "R232": "GND"},
    note="The node's console as /dev/ttyUSB0 on the node; its UART goes to the controller",
)
C("C32", "100n", "+3V3", "GND")

# ---- To the controller: its own cable per slot ----
s.block('To the controller: its own cable per slot')
s.part(
    "J8",
    "Connector_Generic:Conn_02x05_Odd_Even",
    "To the controller (I2C, console)",
    {"Pin_1": "SDA", "Pin_2": "SCL", "Pin_3": "GND", "Pin_4": "CON_TX", "Pin_5": "CON_RX", "Pin_6": "GND", "Pin_7": "INT_N", "Pin_8": "INA_ALERT_N", "Pin_9": "GND", "Pin_10": "GND"},
    "Connector_IDC:IDC-Header_2x05_P2.54mm_Vertical",
)

s.flag("+48V_BUS", "+48V_SW", "+3V3", "VDD18", "GND")
s.text(
    "PF slot board v0.1: schematic for review, not yet laid out.\n"
    "Values marked in the Note field (compensation, RON, LED pinout, ID resistor) are checked on the bench before the PCB.\n"
    "Power path: J1 48 V -> F1 -> U1 surge stopper/switch (SLOT_EN) -> U2 buck -> RS2/U3 meter -> J3 node.\n"
    "Management: node USB -> U6 hub + 100M Ethernet (J7) + U7 console (J8 to the controller)."
)

if __name__ == "__main__":
    s.write(os.path.join(HERE, "slot-board.kicad_sch"), cols=7)
    s.bom(os.path.join(HERE, "slot-board-bom.csv"))
    if s.auto_nc:
        print("not connected (on purpose?):", ", ".join(s.auto_nc))
