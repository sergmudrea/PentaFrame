#!/usr/bin/env python3
"""PF station controller: RP2040 + W5500 (the farm talks to it over the management network),
an I²C channel per slot (2 × TCA9548A), the slots' consoles through a 16:1 UART mux,
4 PWM fans with tachometers, the 48 V supply's DC_OK and remote on/off, an OLED and
temperature sensors. Fed from the 48 V bus.

    python3 controller.py      → controller.kicad_sch, controller-bom.csv
"""
import os
from schgen import Sheet

HERE = os.path.dirname(os.path.abspath(__file__))
R0603, C0603, C0805, C1210 = "Resistor_SMD:R_0603_1608Metric", "Capacitor_SMD:C_0603_1608Metric", "Capacitor_SMD:C_0805_2012Metric", "Capacitor_SMD:C_1210_3225Metric"
SLOTS = 9

s = Sheet("PF station controller", "controller", comment="RP2040 + W5500: power, consoles, fans and the supply of every slot, for pf-registry")
n = {"R": 0, "C": 0}


def R(val, a, b, fp=R0603, note=""):
    n["R"] += 1
    s.part(f"R{n['R']}", "Device:R", val, {"#1": a, "#2": b}, fp, note=note)


def C(val, a, b, fp=C0603, note=""):
    n["C"] += 1
    s.part(f"C{n['C']}", "Device:C", val, {"#1": a, "#2": b}, fp, note=note)


# ---- Power from the 48 V bus: 12 V for the fans, 3.3 V for the logic ----
s.block("Power from the 48 V bus: 12 V for the fans, 3.3 V for the logic")
s.part("J1", "Connector_Generic:Conn_01x02", "XT30 male: 48 V bus", {"Pin_1": "+48V_BUS", "Pin_2": "GND"}, "Connector_AMASS:AMASS_XT30PW-M_1x02_P2.50mm_Horizontal")
s.part("F1", "Device:Fuse", "1 A, 63 V", {"#1": "+48V_BUS", "#2": "+48V_C"}, "Fuse:Fuse_1812_4532Metric")
s.part("D1", "Device:D_TVS", "SMBJ58CA", {"A1": "+48V_C", "A2": "GND"}, "Diode_SMD:D_SMB")
C("2u2 100V X7R", "+48V_C", "GND", C1210)
for ref, out, fb_top, fb_note, ron in [("U1", "+12V", "90k9", "1.2 V x (1 + 90.9/10) = 12.1 V", "604k"), ("U2", "+3V3", "17k4", "1.2 V x (1 + 17.4/10) = 3.29 V", "301k")]:
    tag = ref[1]
    s.part(
        ref,
        "Regulator_Switching:LM5164DDA",
        "LM5164",
        {"VIN": "+48V_C", "EN/UVLO": f"EN{tag}", "RON": f"RON{tag}", "FB": f"FB{tag}", "BST": f"BST{tag}", "SW": f"SW{tag}", "GND": "GND", "EP": "GND", "PGOOD": "NC"},
    )
    R("1M", "+48V_C", f"EN{tag}")
    R("52k3", f"EN{tag}", "GND", note="On above ~30 V")
    R(ron, "+48V_C", f"RON{tag}", note="On-time / frequency: check the LM5164 table for this output")
    C("2n2", f"BST{tag}", f"SW{tag}")
    s.part(f"L{tag}", "Device:L", "47u 1A", {"#1": f"SW{tag}", "#2": out}, "Inductor_SMD:L_Bourns_SRP1245A")
    R(fb_top, out, f"FB{tag}")
    R("10k", f"FB{tag}", "GND", note=fb_note)
    C("22u 25V", out, "GND", C1210)

# ---- RP2040 with its flash, crystal, USB-C (firmware) and SWD ----
s.block("RP2040 with its flash, crystal, USB-C (firmware) and SWD")
gp = {
    0: "CON_TX_MUX",
    1: "CON_RX_MUX",
    2: "MUX_S0",
    3: "MUX_S1",
    4: "I2C0_SDA",
    5: "I2C0_SCL",
    6: "MUX_S2",
    7: "MUX_S3",
    8: "FAN1_PWM_G",
    9: "FAN2_PWM_G",
    10: "FAN3_PWM_G",
    11: "FAN4_PWM_G",
    12: "FAN1_TACH",
    13: "FAN2_TACH",
    14: "I2C1_SDA",
    15: "I2C1_SCL",
    16: "SPI_MISO",
    17: "ETH_CS_N",
    18: "SPI_SCK",
    19: "SPI_MOSI",
    20: "ETH_RST_N",
    21: "ETH_INT_N",
    22: "ONEWIRE",
    23: "BTN1",
    24: "BTN2",
    25: "LED_STATUS",
    26: "FAN3_TACH",
    27: "FAN4_TACH",
    28: "PSU_OK",
    29: "PSU_OFF",
}
rp = {"IOVDD": "+3V3", "VREG_IN": "+3V3", "USB_VDD": "+3V3", "ADC_AVDD": "+3V3", "DVDD": "+1V1", "VREG_VOUT": "+1V1", "TESTEN": "GND", "GND": "GND"}
rp.update({"XIN": "XIN", "XOUT": "XOUT", "RUN": "RUN", "SWCLK": "SWCLK", "SWD": "SWDIO", "USB_DP": "USB_DP", "USB_DM": "USB_DM"})
rp.update({"QSPI_SS": "QSPI_SS", "QSPI_SCLK": "QSPI_SCLK", "QSPI_SD0": "QSPI_SD0", "QSPI_SD1": "QSPI_SD1", "QSPI_SD2": "QSPI_SD2", "QSPI_SD3": "QSPI_SD3"})
for i, net in gp.items():
    name = {26: "GPIO26_ADC0", 27: "GPIO27_ADC1", 28: "GPIO28_ADC2", 29: "GPIO29_ADC3"}.get(i, f"GPIO{i}")
    rp[name] = net
s.part("U3", "MCU_RaspberryPi:RP2040", "RP2040", rp, note="GPIO use: see the net names; firmware in hardware/dock/firmware (to do)")
for _ in range(6):
    C("100n", "+3V3", "GND", note="One at each IOVDD pin")
C("10u", "+3V3", "GND", C0805)
C("1u", "+1V1", "GND")
C("100n", "+1V1", "GND")
s.part("U4", "Memory_Flash:W25Q32JVSS", "W25Q32JV", {"~{CS}": "QSPI_SS", "DO(IO1)": "QSPI_SD1", "IO2": "QSPI_SD2", "DI(IO0)": "QSPI_SD0", "CLK": "QSPI_SCLK", "IO3": "QSPI_SD3", "VCC": "+3V3", "GND": "GND"})
C("100n", "+3V3", "GND")
s.part("Y1", "Device:Crystal", "12 MHz", {"#1": "XIN", "#2": "XOUT_R"}, "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm")
R("1k", "XOUT", "XOUT_R")
C("15p", "XIN", "GND")
C("15p", "XOUT_R", "GND")
R("10k", "+3V3", "RUN")
s.part("SW1", "Switch:SW_Push", "Reset", {"#1": "RUN", "#2": "GND"}, "Button_Switch_SMD:SW_SPST_TL3342")
R("1k", "QSPI_SS", "BOOTSEL")
s.part("SW2", "Switch:SW_Push", "BOOTSEL", {"#1": "BOOTSEL", "#2": "GND"}, "Button_Switch_SMD:SW_SPST_TL3342")
s.part(
    "J2",
    "Connector:USB_C_Receptacle_USB2.0_16P",
    "USB-C: firmware and debug",
    {"VBUS": "VBUS_USB", "GND": "GND", "CC1": "CC1", "CC2": "CC2", "D+": "USB_C_DP", "D-": "USB_C_DM", "SBU1": "NC", "SBU2": "NC", "SHIELD": "GND"},
    "Connector_USB:USB_C_Receptacle_GCT_USB4105-xx-A_16P_TopMnt_Horizontal",
)
R("5k1", "CC1", "GND")
R("5k1", "CC2", "GND")
R("27R", "USB_C_DP", "USB_DP")
R("27R", "USB_C_DM", "USB_DM")
s.part("J3", "Connector_Generic:Conn_01x03", "SWD", {"Pin_1": "SWCLK", "Pin_2": "GND", "Pin_3": "SWDIO"}, "Connector_PinHeader_2.54mm:PinHeader_1x03_P2.54mm_Vertical")
R("330", "LED_STATUS", "LED_K")
s.part("D2", "Device:LED", "green", {"A": "LED_K", "K": "GND"}, "LED_SMD:LED_0603_1608Metric")
s.part("SW3", "Switch:SW_Push", "Menu", {"#1": "BTN1", "#2": "GND"}, "Button_Switch_SMD:SW_SPST_TL3342")
s.part("SW4", "Switch:SW_Push", "Select", {"#1": "BTN2", "#2": "GND"}, "Button_Switch_SMD:SW_SPST_TL3342")

# ---- Management network: W5500 ----
s.block("Management network: W5500 (pf-registry talks to the station over it)")
s.part(
    "U5",
    "Interface_Ethernet:W5500",
    "W5500",
    {
        "AVDD": "+3V3",
        "VDD": "+3V3",
        "AGND": "GND",
        "GND": "GND",
        "TXP": "W_TXP",
        "TXN": "W_TXN",
        "RXP": "W_RXP",
        "RXN": "W_RXN",
        "EXRES1": "W_EXRES",
        "TOCAP": "W_TOCAP",
        "1V2O": "W_1V2",
        "XI/CLKIN": "W_XI",
        "XO": "W_XO",
        "~{SCS}": "ETH_CS_N",
        "SCLK": "SPI_SCK",
        "MISO": "SPI_MISO",
        "MOSI": "SPI_MOSI",
        "~{INT}": "ETH_INT_N",
        "~{RST}": "ETH_RST_N",
        "PMODE0": "+3V3",
        "PMODE1": "+3V3",
        "PMODE2": "+3V3",
        "RSVD": "GND",
        "LINKLED": "W_LED_LINK",
        "ACTLED": "W_LED_ACT",
    },
    note="All auto-negotiation (PMODE 111). Follow WIZnet's W5500 reference schematic for the PHY network",
)
for _ in range(4):
    C("100n", "+3V3", "GND", note="At the AVDD / VDD pins")
R("12k4 1%", "W_EXRES", "GND")
C("4u7", "W_TOCAP", "GND", C0805)
C("10n", "W_1V2", "GND")
s.part("Y2", "Device:Crystal_GND24", "25 MHz", {"#1": "W_XI", "#3": "W_XO", "#2": "GND", "#4": "GND"}, "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm")
C("18p", "W_XI", "GND")
C("18p", "W_XO", "GND")
R("10k", "+3V3", "ETH_RST_N")
R("10k", "+3V3", "ETH_INT_N")
for net in ["W_RXP", "W_RXN"]:
    R("49R9 1%", net, "W_RCT")
C("6n8", "W_RCT", "GND")
for net in ["W_TXP", "W_TXN"]:
    R("33R", net, f"{net}_J")
s.part(
    "J4",
    "Connector:RJ45_Hanrun_HR911105A_Horizontal",
    "RJ45 MagJack: to the management switch",
    {"TD+": "W_TXP_J", "TD-": "W_TXN_J", "RD+": "W_RXP", "RD-": "W_RXN", "TCT": "+3V3", "RCT": "W_RCT", "#8": "GND", "#9": "W_LEDA1", "#10": "W_LED_LINK", "#11": "W_LEDA2", "#12": "W_LED_ACT", "#SH": "GND"},
)
R("330", "+3V3", "W_LEDA1")
R("330", "+3V3", "W_LEDA2")

# ---- I2C: one channel per slot (2 x TCA9548A) ----
s.block("I2C: one channel per slot (2 x TCA9548A), so every slot board is identical")
R("4k7", "+3V3", "I2C0_SDA")
R("4k7", "+3V3", "I2C0_SCL")
for ref, addr, first in [("U6", "0x70", 1), ("U7", "0x71", 9)]:
    nets = {"VCC": "+3V3", "GND": "GND", "1EP": "GND", "SDA": "I2C0_SDA", "SCL": "I2C0_SCL", "~{RESET}": "I2C_RST_N", "A1": "GND", "A2": "GND", "A0": "GND" if addr == "0x70" else "+3V3"}
    for ch in range(8):
        slot = first + ch
        if slot <= SLOTS:
            nets[f"SD{ch}"] = f"S{slot}_SDA"
            nets[f"SC{ch}"] = f"S{slot}_SCL"
    s.part(ref, "Interface_Expansion:TCA9548AMRGER", "TCA9548A", nets, note=f"Address {addr}")
    C("100n", "+3V3", "GND")
R("10k", "+3V3", "I2C_RST_N")

# ---- Slot consoles: 16:1 analog mux each way (one console at a time) ----
s.block("Slot consoles: a 16:1 mux each way, one console at a time")
for ref, com, side in [("U8", "CON_TX_MUX", "CON_TX"), ("U9", "CON_RX_MUX", "CON_RX")]:
    nets = {"COM": com, "S0": "MUX_S0", "S1": "MUX_S1", "S2": "MUX_S2", "S3": "MUX_S3", "~{E}": "GND", "VCC": "+3V3", "GND": "GND"}
    for i in range(SLOTS):
        nets[f"I{i}"] = f"S{i + 1}_{side}"
    s.part(ref, "74xx:CD74HC4067M", "CD74HC4067", nets, note="TX: controller -> slot; RX: slot -> controller")
    C("100n", "+3V3", "GND")

# ---- Slot cables ----
s.block("Slot cables: one 10-pin ribbon per slot")
for i in range(1, SLOTS + 1):
    s.part(
        f"J{10 + i}",
        "Connector_Generic:Conn_02x05_Odd_Even",
        f"Slot {i}",
        {"Pin_1": f"S{i}_SDA", "Pin_2": f"S{i}_SCL", "Pin_3": "GND", "Pin_4": f"S{i}_CON_TX", "Pin_5": f"S{i}_CON_RX", "Pin_6": "GND", "Pin_7": "NC", "Pin_8": "NC", "Pin_9": "GND", "Pin_10": "GND"},
        "Connector_IDC:IDC-Header_2x05_P2.54mm_Vertical",
    )

# ---- Fans: 4-pin PWM, tachometers ----
s.block("Fans: 4-pin PWM (12 V), speed from the tachometers")
for i in range(1, 5):
    s.part(f"Q{i}", "Device:Q_NMOS_DGS", "2N7002", {"D": f"FAN{i}_PWM", "G": f"FAN{i}_PWM_G", "S": "GND"}, "Package_TO_SOT_SMD:SOT-23")
    R("10k", f"FAN{i}_PWM_G", "GND")
    R("10k", "+3V3", f"FAN{i}_TACH_P")
    R("1k", f"FAN{i}_TACH_P", f"FAN{i}_TACH")
    s.part(
        f"J{20 + i}",
        "Connector_Generic:Conn_01x04",
        f"Fan {i}",
        {"Pin_1": "GND", "Pin_2": "+12V", "Pin_3": f"FAN{i}_TACH_P", "Pin_4": f"FAN{i}_PWM"},
        "Connector:FanPinHeader_1x04_P2.54mm_Vertical",
    )

# ---- The 48 V supply: DC_OK and remote on/off ----
s.block("The 48 V supply (Mean Well RSP-750-48): DC_OK and remote on/off")
s.part("J25", "Connector_Generic:Conn_01x04", "To the supply's CN100", {"Pin_1": "PSU_OK", "Pin_2": "GND", "Pin_3": "PSU_RC_P", "Pin_4": "PSU_RC_N"}, "Connector_JST:JST_PH_B4B-PH-K_1x04_P2.00mm_Vertical", note="Check the RSP-750 manual: which pins and which logic switch the output")
R("10k", "+3V3", "PSU_OK", note="DC_OK contact closes to GND when the 48 V is fine")
R("1k", "PSU_OFF", "OPTO_A")
s.part("U10", "Isolator:PC817", "PC817", {"#1": "OPTO_A", "#2": "GND", "#4": "PSU_RC_P", "#3": "PSU_RC_N"}, "Package_DIP:SMDIP-4_W7.62mm", note="Isolated: the supply's remote input floats")

# ---- Screen and temperature ----
s.block("Screen (OLED, I2C1) and temperature sensors (1-Wire)")
R("4k7", "+3V3", "I2C1_SDA")
R("4k7", "+3V3", "I2C1_SCL")
s.part("J26", "Connector_Generic:Conn_01x04", "OLED 128x64 (SSD1306 module)", {"Pin_1": "GND", "Pin_2": "+3V3", "Pin_3": "I2C1_SCL", "Pin_4": "I2C1_SDA"}, "Connector_PinHeader_2.54mm:PinHeader_1x04_P2.54mm_Vertical")
R("4k7", "+3V3", "ONEWIRE")
for i in range(1, 4):
    s.part(f"J{26 + i}", "Connector_Generic:Conn_01x03", f"DS18B20 #{i}", {"Pin_1": "GND", "Pin_2": "ONEWIRE", "Pin_3": "+3V3"}, "Connector_JST:JST_PH_B3B-PH-K_1x03_P2.00mm_Vertical", note=["by the converters", "exhaust", "supply"][i - 1])

s.flag("+48V_BUS", "+3V3", "+12V", "+1V1", "GND")
s.text(
    "PF station controller v0.1: schematic for review, not yet laid out.\n"
    "pf-registry reaches it over the management network (U5): per-slot power on/off and watts (INA226), the node's console (mux U8/U9),\n"
    "fans, the supply's DC_OK and remote off. Values in the Note fields are checked on the bench before the PCB."
)

if __name__ == "__main__":
    s.write(os.path.join(HERE, "controller.kicad_sch"))
    s.bom(os.path.join(HERE, "controller-bom.csv"))
    if s.auto_nc:
        print("not connected (on purpose?):", ", ".join(s.auto_nc))
