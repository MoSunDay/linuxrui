# 2026-11-19 T3.2 Launcher UI 纵切（M1 Batch 2）

- Commit: 待提交（T3.1 亦待人工 commit/tag；本轮改动叠加在工作区）
- 本地代码根: /data2/linuxrui
- Scope: m0-launcher UI/输入/双 surface；纯核心层（scan/index/rank）未动

## What & Why

T2.3 交付的是"探针 popup"：全量列表 + 上下键 + Enter。T3.2 把它变成
真正的 launcher：查询框驱动 T3.1 排名核心、激活回写频率、IME 安全关
闭、xdg-shell 第二 surface 形态，几何/多输出决策落 ADR 0005。

- 查询纵切：`ui/launcher.slint` 加 TextInput（双向绑定 query-text），
  `edited` → `UiAction::QueryChanged` → runner 用 `rank::rank` 重建过滤
  模型（`view::filter_indices`/`apply_query`），selected-index/action-index
  复位。Enter 激活走 `filtered[index]` → `rank::record_launch` 回写
  （进程内存，不落盘，ADR 0005 #5）+ `FREQ_RECORDED <id>=<n>` 证据行
  → launch-core spawn（闭债务 #3 前半）。
- 输入 seam 扩展：`--inject-text SPEC`（`script.rs`）——键名/字面文本/
  `preedit`/`commit`/`sleepN`，字符逐个走 `WindowEvent::KeyPressed`，
  与真实键同一条 Slint 输入路径；`--inject-keys` 保持原语义，新增
  Left/Right/Backspace 映射（真实键盘路径原本丢弃 Backspace 的缺口一
  并补上）。
- IME 安全关闭：`ime.rs` 纯状态机 `ImeGuard`——Dismiss/Submit 在组合
  态先提交组合文本（popup 不关、不启动），失焦（true→false 转变）同
  样提交；5 个单测锁表。真实 text-input-v3 接线因 sway 1.7 headless
  无键盘能力（apt jammy 无 ≥1.8）记为平台限制（ADR 0005 #4）。
- 双 surface：`--mode overlay|window`（`mode.rs`）。overlay 走原
  layer-shell 路径；window 走 sctk `XdgShell::create_window` +
  `WindowDecorations::ClientOnly`（无标题栏，ADR 0005 #3），configure
  的 None 轴保持设计尺寸（镜像 T2.3 零轴规则），close → exit 0。渲染
  路径两形态共用。
- Actions 最小呈现：模型带 `action-names`；Right 进入 action 列表
  （无动画高亮），Left/Esc 退出，Enter 经 `plan_for_action`（继承
  Terminal，不带 desktop file）spawn；action 激活不计频率（表只排名
  应用选择）。键路由在 TextInput 的 `key-pressed` 拦截（焦点 TextInput
  会吞掉方向键/回车——ADR 0005 #6）。
- 几何/多输出：维持 480×400、顶锚 margin 96、输出由合成器选择
  （sway = seat 焦点输出）；多输出规则与 FOCUS/text-input 复评点记
  ADR 0005（#1/#2/#4）。
- harness：`scripts/sway-headless-launcher.sh` 新增 C（注入 "m3" 过滤
  →Enter→marker+SPAWN_OK+FREQ_RECORDED）、D（两次 `--query te` 对比
  `--boost TextEditor.desktop` 同层翻转；desktop ID 按 T3.1 XDG 语义带后缀）、E（preedit→Esc 提交不关→再 Esc 关闭，
  截图证明第一 Esc 后 popup 仍在）；fixture 增加 TextEditor（不影响
  A/B 行序，M3Marker 仍 index 2）。

## 证据

- 单测：crate 47 → 68（ime 5、script 7、mode 4、view 4、keys +3）。
- `scripts/sway-headless-launcher.sh`：A/B 回归 + C/D/E 新断言全 PASS
  （summary + 截图归档 docs/evidence/0005-*）。
- ADR 0005 记录四项决策与平台限制；changelog 本文件。
- 验证期修掉一处接线缺口：filtered 视图原仅在 query-changed 时填充，
  空 query 下 Enter 静默无效（harness run A 表现为"挂起"实为永不退
  出）；`runner::run` 现以空查询恒等映射种子化 filtered。harness 侧
  `FREQ_RECORDED M3Marker.desktop=1` / `--boost TextEditor.desktop`
  期望值同步对齐 desktop ID 语义。
- 验证记录：`docs/verification/2026-11-19-t32-launcher-app-ui.md`（runs
  A–E 全 PASS，9 项像素审计全 True）。

## 涉及文件

新增：`ime.rs` `mode.rs` `script.rs` `view.rs`、ADR 0005、本 changelog。
修改：`launcher.slint`（重写）、`wayland.rs`（双 surface）、`runner.rs`
（查询/IME/注入/激活）、`main.rs`（CLI）、`keys.rs` `ui_state.rs`
`spawn.rs`、harness 脚本。
