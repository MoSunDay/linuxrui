# 2026-11-21 T4.3 SNI Watcher/Host 系统托盘（M2 Batch 2）

- Commit: 本批（`v0.9.2-t43`）
- Scope: `sni_model.rs`、`sni.rs`、`render.rs` tray chips、
  `m2-sni-item`、`sway-headless-m2.sh` sni 段

## What & Why

- 计划 §4 tray 行契约：StatusNotifierItem 子集，仅 SNI 协议，绝不
  实现 XEmbed 时代兼容；DBusMenu 交互留 T4.4 硬门槛（未验收则关
  tray）。
- 单 worker 线程持 `zbus::blocking::Connection`：抢先持有
  `org.kde.StatusNotifierWatcher`（`DoNotQueue`——名字被占即返回
  `SNI_WATCHER_TAKEN`，绝不抢名），否则以 Host 身份绑定外部
  Watcher（seed 已注册 items + `RegisterStatusNotifierHost` + 双信号
  订阅）。
- 外部 Watcher 消亡：Host 侧经 `NameOwnerChanged` 感知，复用
  `lifecycle.rs` 有界退避（500ms 翻倍至 8s，5 次）接管名
  （`SNI_WATCHER_LOST`/`SNI_WATCHER_TAKEOVER`/`SNI_WATCHER_GAVE_UP`
  令牌齐备）；item 总线名消亡即按路径清除并广播 Unregistered。
- 纯模型 `SniModel` 与 bus glue 分离：双方言服务串解析
  （`name` / `name/path`）、(name,path) 去重、显示属性惰性补读
  （Id/Title/IconName/Menu，挂起只延迟自身 chip 标签）。
- tray chip 用 ACCENT 墨（区别于 tasklist 的 DIM/TEXT+下划线），
  像素审计可盲辨；布局延续 tasklist 的丢放不溢出规则。
- mock `m2-sni-item`（独特总线名 + SNI 属性子集 + `--re-register`
  观察 Watcher 名变迁），harness sni 段在私有 `dbus-run-session`
  总线上演完持有/注册/消亡/让位/接管/重注册全链路。

## Evidence

- `docs/evidence/0012-t43-sni/`（summary + 双 panel/mock 日志 + 调用
  记录 + 2 截图 + tasklist/T2.2 回归 summary）
- `docs/verification/2026-11-21-t43-sni.md`（14 行矩阵全 PASS）
- `cargo test -p m0-panel` 44 绿；tasklist 段与 T2.2 回归 PASS
