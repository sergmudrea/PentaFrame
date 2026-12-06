# pxe

Сетевая загрузка узлов и образ узла. Пошагово: [docs/quickstart.md](../docs/quickstart.md).

| Файл | Что делает |
|---|---|
| `setup-pxe.sh` | превращает главный узел в сервер загрузки: dnsmasq (proxy-DHCP + TFTP), iPXE, nginx на :8080 |
| `dnsmasq-pentaframe.conf.in` | шаблон proxy-DHCP: роутер не трогаем |
| `boot.ipxe.in` | скрипт iPXE: ядро, initrd и squashfs по HTTP, адрес реестра в командной строке ядра |
| `build-image.sh` | сборка live-образа Debian 13 (mmdebstrap): k3s, pf-agent, pf-registry, центр сертификатов фермы, юниты |
| `overlay/` | файлы образа: DHCP на всех сетевых, `pf-disk` — локальный диск под данные, зашифрованный TPM |

Проверка: CI собирает образ в контейнере Debian 13 и грузит его в QEMU по цепочке PXE → iPXE → HTTP, пока узел не вступит в ферму (`lab/e2e/qemu-boot.sh`).
