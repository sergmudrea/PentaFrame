# orchestrator

[English](../../orchestrator/README.md) · **Русский**

Код оркестратора живёт в `crates/pf-registry/src/orchestrator.rs` (сервисы и задачи поверх k3s) и `leader.rs` (выборы лидера). Описание: [docs/stage3-orchestrator-panel.md](stage3-orchestrator-panel.md), [docs/stage4-control-nodes.md](stage4-control-nodes.md).

Здесь будут манифесты для самого k3s (общий том, kube-vip, мониторинг) и каталог сервисов, когда он переедет из кода в файлы.
