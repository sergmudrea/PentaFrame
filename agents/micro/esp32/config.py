# Settings of this device. The join code comes from the farm: /micro code (valid one hour, once).
WIFI = "my-wifi"
WIFI_PASSWORD = "change-me"
FARM = "https://192.168.1.121:7700"
CODE = "ABCD234567"
NAME = "esp-kitchen"
BOARD = "esp32"
TAGS = ["kitchen"]
EVERY = 10  # seconds between polls

# Pins: None = not connected.
RELAY_PIN = 26
RELAY_INVERTED = False  # many relay boards switch on at 0
LED_PIN = 2
BUZZER_PIN = None
DS18B20_PIN = None  # a DS18B20 thermometer (with a 4.7 kΩ pull-up)
CHIP_TEMPERATURE = False  # the chip's own sensor: rough, warmer than the room
