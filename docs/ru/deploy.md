# deploy

[English](../../deploy/README.md) · **Русский**

| Файл | Что это |
|---|---|
| `bootstrap-control.sh` | превращает первую машину в главный узел: k3s (etcd, WireGuard, шифрование секретов), центр сертификатов, 2FA, pf-registry, агент; по желанию плавающий IP (kube-vip) |
| `registry.example.toml` | пример `/etc/pf/registry.toml` со всеми настройками |
| `pf-registry.service`, `pf-agent.service`, `k3s.service`, `k3s-agent.service` | systemd-юниты |
| `catalog/` | пример своего сервиса для `/etc/pf/catalog/` |
| `setup-nfs-storage.sh` | узел фермы как общее хранилище NFS (внешний NAS подключается из панели) |
| `setup-remote.sh` | вход в ферму из интернета: WireGuard `pf-remote`, доступ только к сети фермы ([remote-access.md](remote-access.md)) |
| `setup-hexstrike-mcp.sh` | подключает инструменты HexStrike к мозгу фермы (MCP) |
| `setup-browser.sh`, `pf-browser.py` | настоящий браузер (Chromium без окна) для мозга ([personal-agent.md](personal-agent.md#браузер)) |
| `install-vm.ps1`, `install-vm.sh`, `pentaframe.vmx` | готовая ферма в ВМ VirtualBox/VMware на Windows, Linux, Mac на Intel ([vm.md](vm.md)) |
| `install-windows.ps1` | Windows с нуля (и Home тоже): личный агент или первый главный узел в WSL2 ([windows.md](windows.md)) |
| `wsl-farm.sh`, `build-wsl-rootfs.sh` | первый главный узел внутри WSL; корневая система Debian 13 для WSL (собирает CI) |
| `setup-toolbox.sh` | инструменты для документов, OCR, звука и видео для мозга, плюс Node.js/uv для MCP-серверов |
| `install-vps.sh` | ферма на арендованном VPS: сначала файрвол (Tailscale / разрешённые адреса), строгое одобрение, затем подключение к домашней ферме островом ([vps.md](vps.md)) |
| `install-standalone.sh` | мозг на одном обычном компьютере как личный ИИ-агент, без фермы ([personal-agent.md](personal-agent.md)) |
| `make-deb.sh` | сборка .deb-пакетов (делает CI) |
