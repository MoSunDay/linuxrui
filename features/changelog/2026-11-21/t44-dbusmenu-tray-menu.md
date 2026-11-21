# 2026-11-21 T4.4 DBusMenu 托盘菜单（M2 Batch 2）

- Commit: 本批（`v0.9.3-t44`）
- Scope: `menu_model.rs`、`dbusmenu.rs`、`render.rs`（menu_paint +
  tray_chip_at）、`popup.rs`、`state.rs`（seat/pointer）、`main.rs`、
  `m2-sni-item`（DBusMenu 服务端）、`m2-cursor`、
  `sway-headless-m2.sh` menu 段

## What & Why

- 计划 §4 tray 行契约：最小 `com.canonical.dbusmenu` 客户端子集——
  `GetLayout(0, 2, [])` 解析 `(ia{sv}av)` 顶层行（label/enabled，
  separator 与无 label 行丢弃）、激活走 `AboutToShow` + `Event
  ("clicked")`；这是 T4.4 硬门槛，验收已过故 tray 保持开放。
- 纯决策层 `MenuModel`：generation 配对开请求与总线应答（迟到的
  应答打不开新菜单；close() 递增 generation 使在途应答失效）、
  hover 限幅、click 仅对 enabled 行返回 id。`menu_size`/`row_at`
  与渲染同一组常量（行高 30、边距 8/12、最小宽 120）。
- 弹窗 `popup.rs`：第二个 Top|LEFT layer surface，margin 定位在
  所属 chip 正下方（top=bar 高、left=chip_x）、exclusive zone -1、
  自有 shm 池与双缓冲轮换（沿用 T2.3 探针结论）；configure/closed
  事件在 `state.rs` 按 LayerSurface 等值路由。
- 指针接线：sctk SeatState + `delegate_seat/pointer`，样本以
  surface 等值归类 Bar/Popup 后由主循环决策（chip 按下开/关、弹窗
  Motion→hover、Press→激活并关闭、bar 他处按下即关）。
- headless 输入：sway seat 无能力位时 wlroots 拒绑 wl_pointer（实
  测协议错误），新增 `m2-cursor`（zwlr_virtual_pointer_v1 长驻会话，
  stdin 命令 move/press/release/click）作为 harness 注入器。
- mock 扩展：`m2-sni-item` 挂 `com.canonical.dbusmenu` 服务端
  （/MenuBar，3 行含 1 禁用行，手构 `(ia{sv}av)` wire shape，事件
  落 calls 文件）；harness menu 段以像素审计走完 开→禁用行拒绝→
  悬停→激活→关 全链路。

## Evidence

- `docs/evidence/0013-t44-menu/`（menu 段 5 截图 + summary + 双端
  日志 + calls 记录 + cursor.log；tasklist/sni/T2.2 回归 summary）
- `docs/verification/2026-11-21-t44-dbusmenu.md`（14 行矩阵全 PASS）
- `cargo test -p m0-panel` 56 绿；tasklist/sni 段与 T2.2 回归 PASS
