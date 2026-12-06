# pxe

**Не сделано.** Сетевая загрузка и образ узла — следующий обязательный этап, без него «вставил и работает» не получится. План: [docs/stage2-autojoin.md](../docs/stage2-autojoin.md), разделы 2–3.

Что здесь будет:
- `dnsmasq.conf` — proxy-DHCP + TFTP (домашний роутер не трогаем)
- `boot.ipxe` — меню iPXE: ядро и initrd по HTTP, `pf.registry=` в командной строке ядра
- `build-image.sh` — сборка live-образа Debian 13 через `mmdebstrap`: k3s, pf-agent, юниты из `deploy/`
