# orchestrator

Код оркестратора живёт в `crates/pf-registry/src/orchestrator.rs` (сервисы и задачи поверх k3s) и `leader.rs` (выборы лидера). Описание: [docs/stage3-orchestrator-panel.md](../docs/stage3-orchestrator-panel.md), [docs/stage4-control-nodes.md](../docs/stage4-control-nodes.md).

Здесь будут манифесты для самого k3s (общий том, kube-vip, мониторинг) и каталог сервисов, когда он переедет из кода в файлы.
