# Готовая ферма в виртуальной машине (VirtualBox, VMware)

[English](../vm.md) · **Русский**

Самый быстрый старт на компьютере, которым уже пользуешься: скачиваешь готовую виртуальную машину, и она сама становится первым главным узлом фермы. Подходит любая Windows (10 или 11, Home или Pro), Linux или Mac на Intel. Без флешки, без загрузки по сети, без знания Linux.

## Одна команда

**Windows**, PowerShell **от администратора**:

```powershell
irm https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest/install-vm.ps1 | iex
```

**Linux / Mac на Intel** (с установленным VirtualBox):

```bash
curl -sfL https://github.com/sergmudrea/pentaframe-pre-model/releases/download/latest/install-vm.sh | sh
```

Что происходит:
1. **VirtualBox:** берётся установленный; на Windows, если его нет, ставится через `winget`. Если стоит **VMware Workstation/Player**, используется он (выбор: `$env:PF_HYPERVISOR='vmware'`).
2. **Скачивается** `pentaframe-vm.zip` из последнего релиза: около 1 ГБ, диск на 32 ГБ с Debian 13, k3s, реестром, агентом и мозгом.
3. **Создаётся ВМ:**
   - половина памяти (4–16 ГБ) и потоков компьютера (менять через `PF_VM_RAM_MB`, `PF_VM_CPUS`);
   - сетевая карта **мостом** к той, через которую ты выходишь в интернет: кабель или Wi-Fi.
4. **Создаётся токен администратора** и передаётся в ВМ: в VirtualBox через серийный номер BIOS, в VMware через `guestinfo`. Он же сохраняется в `PENTAFRAME-VM\admin-token.txt`.
5. **ВМ запускается без окна**, а при входе в Windows она стартует сама (задача планировщика). Windows перестаёт засыпать от сети.
6. **Первый запуск — 5–15 минут.** ВМ:
   - получает адрес от роутера;
   - становится первым главным узлом (`bootstrap-control.sh`);
   - поднимает файловый сервер для `install-node.sh`;
   - объявляет себя в сети как **`pentaframe.local`**.
7. **Печатается** `https://pentaframe.local:7700/` и токен.

Браузер предупредит о сертификате (у фермы свой центр сертификации). Открой всё равно или установи `/etc/pf/ca.crt` из ВМ на свои устройства.

## Дальше

- **Ферма уже работает:**
  - мозг и окна чата ([personal-agent.md](personal-agent.md));
  - сервисы из каталога;
  - VPN, письма и Telegram ([remote-access.md](remote-access.md)).
- **Другие компьютеры вступают:**
  - Linux — командой `curl -sfL http://<адрес-ВМ>:8080/install-node.sh | sudo sh`;
  - ноутбуки без Ethernet — установочной флешкой ([any-hardware.md](any-hardware.md#установочная-флешка));
  - Windows/Mac — плагином ([other-os.md](other-os.md)).
- **Вход с 2FA** сначала выключен: на ВМ без экрана код было бы негде показать. Включается в ВМ командой `pf-registry --config /etc/pf/registry.toml --init-totp`, дальше добавь выведенные строки, как подскажет панель.
- **Загрузка по сети для других машин** из ВМ (proxy-DHCP в домашней сети) — по желанию: `sudo sh /opt/pentaframe/pxe/setup-pxe.sh SERVER=<адрес-ВМ> MODE=proxy NETWORK=<например 192.168.1.0>`, затем собрать образ узла ([quickstart.md](quickstart.md)).

## Полезно знать

- **ВМ работает, пока работает компьютер.** Чтобы ферма была включена всегда, позже сделай главными ещё две машины (всего три, в панели): тогда ферма работает и с выключенной ВМ.
- **Мост через Wi-Fi работает** для самой ВМ. Другим машинам для загрузки по сети всё равно нужен кабель.
- **Mac на Apple Silicon** эту x86-ВМ не запустит. Там используй агента ([personal-agent.md](personal-agent.md)), а главным узлом — машину с Linux или Windows.
- **Hyper-V** (Windows Pro) — путь через плагин ([windows.md](windows.md)). В современных версиях Hyper-V и VirtualBox уживаются, но с включённым Hyper-V VirtualBox работает медленнее.
- **Удаление:** VirtualBox — `VBoxManage unregistervm PENTAFRAME --delete`, VMware — удалить ВМ из библиотеки; затем папку `PENTAFRAME-VM` и задачу планировщика «PENTAFRAME VM».

**Состояние:** CI проверяет саму ВМ:
- установщик пишет диск ВМ;
- свежая копия грузится в QEMU, как новая ВМ VirtualBox, с токеном в серийном номере BIOS;
- она сама становится рабочим главным узлом с этим токеном, не показывая его на экране, и раздаёт `install-node.sh`;
- диск упаковывается для VirtualBox/VMware и публикуется.

Установщик для PowerShell на настоящей Windows проверяется только на синтаксис. **Ещё не запускалось:** в настоящих VirtualBox и VMware, mDNS в домашней сети.
