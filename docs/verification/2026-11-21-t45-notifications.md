# T4.5 验证：org.freedesktop.Notifications 服务端 + 通知弹窗

- Scope: `notify_model.rs`（纯存储/纯决策，边界全量程）、
  `notify_model_tests.rs`、`notifyd.rs`（worker + 轮询句柄）、
  `notifyd_iface.rs`（Notify/CloseNotification/Capabilities/
  ServerInformation + 两信号）、`notify_launch.rs`（desktop-entry
  解析→直启）、`render.rs`（notify_paint/layout/size/action_at）、
  `popup.rs`（Placement::BelowRightEdge）、`state.rs`
  （PointerTarget::Notify）、`main.rs`（弹窗接线 + `--notify-only`）、
  `lifecycle.rs`（effect_token）、`m2-notify-client`（脚本化调用方）、
  `sway-headless-m2.sh` notify 段 + `m2-harness-lib.sh`（公共审计库拆分）
- 契约: 计划 §6.5 通知行——Notifications 1.2 服务端子集、**已有
  owner 时不抢名、不双弹窗**、失败降级为可诊断 token；§9.3 通知行
  上限/截断/丢弃/拒绝 + sender 所有权 + 洪水限速；§10.1 单测
  「通知限速和 sender 所有权」；§12 第 7 项前半（:324）

## 关键发现

1. **sender 所有权钩子**：zbus 5.19 接口方法可声明
   `#[zbus(header)] hdr: Header<'_>`，`hdr.sender()` 给出调用方
   unique name——替换与关闭的所有权判定、`NOTIFY_CLOSE_REJECTED
   id= sender=` 诊断均以此为据；所有权**仅**覆盖 replace/close：
   一次性客户端退出后其通知存续（无 close-on-vanish），外来替换
   铸新 id 且原行保留（实测 id=3 存活至被 LRU 逐出）。
2. **不抢名**：`request_name_with_flags(DoNotQueue)` 返回 Exists 时
   仅记 `NOTIFYD_NAME_TAKEN owner=<unique name>` 并继续 grace 退出，
   名字与弹窗绝不争抢；第二进程退出码 0（exit=grace-elapsed），
   原 owner 服务不受影响（S10）。
3. **notify-only 生命周期**（ADR 0009）：空模型也起 grace 时钟
   （busy 语义 = 模型非空，种子为已占用）；窗内请求触发
   `exit-revoked` 并重置窗口；kill -9 后名字即刻可被重活化进程
   取回（S11）。runuser 包装下 `kill -9 <wrapper pid>` 会孤儿化
   真实面板进程（名字被孤儿占住）——harness 必须按 pid 后缀 comm
   名 `pkill -x pb$$` 打真实进程。
4. **字体子集无小写字形**：绘制跳过未知字形但步进照计，且
   `text_width` 对含未知字符的串返回 None（`wrap_words` 退化为逐
   词一行）——harness 全部文案用字形安全集（A–Z 0-9 `: . - /` 空格）。
5. **像素审计奇偶性**：卡高为偶数时 1px 下边框落在 step-2 采样
   网格之外，边框判定只能依赖左侧边框列（≥ height/2 个 accent
   采样）；"消失"审计前必须把光标移出审计区（白色光标精灵按
   色距会被计为正文墨水）。
6. **M4 延后**：锁定/解锁时的通知隐私遮蔽需要可信锁屏适配器
   （当前无），随 M4 gate 一并落地（计划 §6.5 隐私行），T4.6
   收尾文档同步记录。

## 验证矩阵（真 sway 1.7 headless + 双私有会话总线）

| 场景 | 断言 | 结果 |
|---|---|---|
| S1 通知到达 | `NOTIFY_ADDED id=1` + 右上弹窗卡（ink=10680, accent=60） | PASS |
| S2 动作悬停 | 整行 ACCENT 带（accent=2109） | PASS |
| S2 default 动作 | `ActionInvoked id=1 key=default` + `Closed reason=2` + `NOTIFY_APP_ACTIVATED entry=org.m0.NotifyTarget` + 标记文件落盘 | PASS |
| S2 弹窗消失 | 激活后 unmapped（ink=0） | PASS |
| S3 同 sender 替换 | `NOTIFY_REPLACED id=2`（id 保持）+ 新文案像素 | PASS |
| S6 owner 关闭 | `CLIENT_SIGNAL ... reason=3` + `NOTIFY_CLOSED id=2` + 弹窗消失 | PASS |
| S5 外来关闭 | `NOTIFY_CLOSE_REJECTED id=3 sender=:1.x`、无信号、通知保留 | PASS |
| S4 外来替换 | `NOTIFY_FOREIGN_REPLACE id=4`（新 id）+ 调用方退出后弹窗存续 | PASS |
| 弹窗点击关闭 | `NOTIFY_DISMISSED id=4/id=3` + unmapped | PASS |
| S7 超限截断 | `NOTIFY_TRUNCATED id=5` + `NOTIFY_ACTIONS_DROPPED id=5 kept=3` + 有界卡（ink=12816） | PASS |
| S8 每 sender 限速 | 6 连发 → 恰 2 条 `NOTIFY_RATE_DROP` | PASS |
| S8 全局逐出 | 10 个独立 sender busctl → 6 条 `NOTIFY_EVICTED` + owner 收 `reason=4` | PASS |
| S8 排空 | 全部过期后 unmapped | PASS |
| S9 默认时限 | expire=-1 → 5s 后 `NOTIFY_EXPIRED` + 弹窗消失 | PASS |
| S10 名字冲突 | 第二面板 `NOTIFYD_NAME_TAKEN owner=` + `grace-started` + `exit=grace-elapsed` 退出；面板 A 照常服务（像素） | PASS |
| S11 notify-only | `NOTIFYD_OK` → 窗内请求 `exit-revoked` → 二次 grace → `exit=grace-elapsed` 进程消失 | PASS |
| S11 崩溃重活化 | kill -9 → 重启 `NOTIFYD_OK` → Notify 可用（fresh id） | PASS |
| 面板存活 | PANEL_ALIVE=yes（全场景无 panic） | PASS |
| T4.4 menu 回归 | 全审计 pass | PASS |
| T4.3 sni 回归 | 全审计 pass | PASS |
| T4.2 tasklist 回归 | 全审计 pass | PASS |
| T2.2 基线回归 | sway-headless-panel.sh pixel audit 全 True | PASS |
| 单元（模型/布局/解析/命中） | 77 tests 全绿 | PASS |

降级路径：无会话总线 → `NOTIFYD_DISABLED reason=no-session-bus`；
名被占 → `NOTIFYD_NAME_TAKEN owner=`（诊断，不弹窗）；owned 后信号
发射失败 → `NOTIFY_BUS_LOST` → Disconnected 退出；弹窗建立/绘制失败
→ `NOTIFY_POPUP_FAILED` / `NOTIFY_POPUP_DRAW_FAILED`（服务不断）；
无合成器 → `PANEL_MODE mode=notify-only reason=no-compositor`。

## 复现

    cargo test -p m0-panel
    scripts/sway-headless-m2.sh notify <m0-panel> <m2-toplevel-client> \
      <outdir> <m2-notify-client>   # m2-cursor 取自 panel 同目录

原始证据: `docs/evidence/0014-t45-notify/`
