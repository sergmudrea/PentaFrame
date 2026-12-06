# pxe

[English](../../pxe/README.md) · **Русский**

Загрузка узлов по сети, образ Debian 13 и установка на диск. Пошагово: [docs/first-unit.md](first-unit.md), [docs/quickstart.md](quickstart.md).

## Как это работает

```
узел включается → PXE (сетевая карта) → dnsmasq даёт iPXE → boot.ipxe
→ спрашивает реестр: GET :8081/pxe/boot/<MAC>
   ├─ новая машина / «Переустановить» → установщик (live Debian, pf.install=disk)
   │     → pf-install пишет систему на диск, GRUB (BIOS+UEFI), сообщает реестру → перезагрузка
   └─ уже установлена → загрузка с её диска
→ pf-disk: раздел данных (LUKS2 + TPM) → pf-agent вступает в ферму
```

Если реестр недоступен или не уверен, узел **всегда грузится с диска**: ошибочная переустановка могла бы стереть данные.

## Файлы

| Файл | Что делает |
|---|---|
| `setup-farm-network.sh` | главный узел — роутер фермы: вторая сетевая к свитчу станции, подсеть 10.77.0.0/24, DHCP, NAT; из дома в ферму не зайти |
| `setup-pxe.sh` | сервер загрузки: iPXE по TFTP, nginx :8080 (образ, бинарники, CA, `install-node.sh`); режим `farm` или `proxy` (общая сеть с роутером) |
| `dnsmasq-farm.conf.in` | DHCP + загрузка по сети в подсети фермы |
| `dnsmasq-pentaframe.conf.in` | proxy-DHCP, если ферма в одной сети с домашним роутером |
| `boot.ipxe.in` | первый скрипт iPXE: спросить реестр, что делать с этой машиной |
| `build-image.sh` | сборка образа Debian 13 (mmdebstrap): k3s, pf-agent, pf-registry, центр сертификатов, юниты, GRUB |
| `install-node.sh` | подключение любого компьютера с Linux одной командой: настольные, ноутбуки (крышка, сон, предел заряда), серверы, Raspberry Pi 4/5 (64 бита), Debian/Ubuntu/Fedora/Arch/openSUSE, кабель или Wi-Fi |
| `make-usb.sh` | установочная флешка (BIOS/UEFI, кабель или Wi-Fi) для машин, которые не грузятся по сети ([any-hardware.md](any-hardware.md#установочная-флешка)) |
| `setup-gpu-node.sh` | драйвер и container runtime для видеокарты узла: NVIDIA, AMD, Intel ([any-hardware.md](any-hardware.md#видеокарты-как-подключаются-и-как-ими-пользуются-сервисы)) |
| `check-hardware.sh` | проверка, чем компьютер может быть в ферме, ничего не меняет ([any-hardware.md](any-hardware.md)) |
| `install-host.ps1` | плагин для Windows: агент + Hyper-V ([docs/other-os.md](other-os.md)) |
| `install-host.sh` | плагин для macOS (Lima) и FreeBSD (bhyve) |
| `overlay/usr/local/sbin/pf-install` | установщик на диск. Пишет только на пустой диск или диск фермы, если не разрешено `wipe_foreign_disks` |
| `overlay/usr/local/sbin/pf-disk` | раздел данных: LUKS2 с ключом в TPM 2.0 этой машины (без TPM — без шифрования, с предупреждением) |

## Разметка диска узла

| Раздел | Размер | Назначение |
|---|---|---|
| bios_grub | 1 МиБ | загрузчик для старого BIOS |
| pf-efi | 512 МиБ | загрузчик UEFI |
| pf-root | 24 ГиБ | Debian 13 + k3s + агент |
| pf-data | остаток | ключ узла, образы контейнеров, данные (зашифровано) |

## Настройки в `/etc/pf/registry.toml`

```toml
[pxe]
listen = "0.0.0.0:8081"
image_url = "http://10.77.0.1:8080"
registry_url = "https://10.77.0.1:7700"
pxe_url = "http://10.77.0.1:8081"
mode = "disk"                 # "ram": работать из памяти, без установки
wipe_foreign_disks = false    # true: разрешить стирать диски со старой системой
```

Проверка в CI: `lab/e2e/qemu-boot.sh` — первая загрузка ставит систему, вторая уходит на диск и вступает в ферму.
