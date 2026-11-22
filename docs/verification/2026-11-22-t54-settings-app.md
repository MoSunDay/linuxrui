# T5.4 m0-settings 验证：xdg toplevel 设置窗（自绘 + 单例 + i18n + 原子保存）

日期：2026-11-22 · 代码：本批（T5.4）· 计划 §"常规 launcher、settings
用 xdg-shell"、§"settings 每会话固定单例"、§"原子写入/未来版本验收" ·
证据 `docs/evidence/0019-t54-settings/`

## 结论

`crates/m0-settings` 离线构建/46 单测全绿，`scripts/t54-settings.sh`
四阶段（singleton/keys/i18n/save）在真实 sway 无头会话内端到端
**T54-HARNESS PASS**。依赖树零 slint（`deps-tree.txt`），新增外部包
`sys-locale 0.3.2`、`icu_locale_core/fallback 2.4.0` 均已在 vendor 快照。

## 1. 依赖姿态（cargo tree，证据 deps-tree.txt）

- sctk 0.19.2（`default-features=false, features=["xkbcommon"]`，与
  m0-launcher 同款最小集）、wayland-client、zbus 5.19.0（default-on，
  单例是核心 UX）、config-core、text-core、sys-locale 0.3.2、
  icu_locale_fallback/core =2.4.0。
- `grep -ci slint deps-tree.txt` = 0：设置窗是 xdg toplevel + wl_shm
  自绘（480x420、双 slot、damage_buffer+commit），文本经 text-core。

## 2. 单元测试（cargo test --offline --locked -p m0-settings：46 过 0 挂）

| 模块 | 数量 | 覆盖要点 |
| --- | --- | --- |
| model_tests | 14 | 行序/Save 在 Quit 前；Up/Down/Tab 环移 + FOCUS 令牌；Enter 循环 theme light→dark→auto；position 仅 top/bottom 二态；hour12 on/off 令牌；Left/Right ±4 clamp 24..96 且仅高度行生效；Save→`SETTINGS_SAVED`+Effect::Save；Esc→QUIT；from_config 双向映射 |
| apply | 6 | edits 恰好覆盖 5 个可编辑字段、其余节保真；缺文件 base 钉到 v2；save→load 回环 + `schema_version==2`；schema 3 拒写且不落文件；SAVE_OK/ERR 令牌格式；坏目录 io 失败令牌不带内容 |
| view_tests | 8 | pick_fonts 层优先/家族边界（NotoSansCJK≠NotoSans 层）/Regular 切优先/嵌套目录/空树；row_value 双语取值；布局 label 左 value 右贴边、焦点行标记；paint 背景/墨迹/焦点条（B,G,R,X 线序读回） |
| messages | 7 | en/zh_CN 全 id 完整（all_ids 锁）；语言探测（M0_LANG、zh-Hant-TW→zh 子标签次级、en 兜底）；lang_token 稳定 |
| input | 4 | 键名映射；inject spec 解析（键/裸小数睡眠/范围 0..=60s/坏名拒绝）；total_sleep 归一 -0.0；调度器 deadline 折叠 |
| singleton | 4 | 名字常量=ADR 0007；无地址→no-session-bus；不可达地址→connect-failed（按给定地址建连，不受宿主 bus 干扰）；claim_token 稳定 |
| main | 3 | 参数默认/--help/坏参；--lang、--inject-delay-ms；inject spec 在解析期即校验 |

（宿主字体缺失的布局/绘制用例按 SKIP 留痕；本机
NotoSansCJK-Regular.ttc + DejaVuSans.ttf 齐备，全部实跑。）

## 3. 构建

- `cargo build --offline -p m0-settings` ✅ 0 警告
- `cargo clippy --offline -p m0-settings --all-targets` ✅ 0 警告
- `cargo fmt --check` ✅；`cargo build --offline --release` ✅

## 4. harness（scripts/t54-settings.sh，真实 sway 无头 + dbus-run-session）

每阶段独立会话（私有 XDG_RUNTIME_DIR/CONFIG_HOME，1280x800 HEADLESS-1，
`for_window [app_id="m0-settings"] floating enable`），全部进程以非特权
m0run 运行；`wait_exit` 有界等待保证卡死窗口挂不掉 harness。

| 阶段 | 操作 | 断言 | 判定 |
| --- | --- | --- | --- |
| singleton | A 启动并驻留；B 再启；C 无 DBUS 变量探测 | A `SETTINGS_SINGLETON_OWNER`+READY 存活；B `SETTINGS_SINGLETON_EXIT` 自退 rc=0；C `…_DEGRADED reason=no-session-bus` 仍 READY | pass |
| keys | `--inject-keys Down,Down,Enter,0.3,Escape` | 严格有序 `READY→FOCUS row=1→row=2→EDIT row=position value=bottom→QUIT`，rc=0，无 row=3 泄漏 | pass |
| i18n | M0_LANG=en 与 zh-CN 各一窗（注入 Escape 定时自杀），grim 截屏 + PIL | 两语 `SETTINGS_START lang=… fonts=2`；窗体 bg/墨迹/标题/焦点条在位；en 墨迹 233px、zh 162px、双语帧差 896px（真本地化非 tofu 复制） | pass |
| save | 预写 v2 config（theme=light、height_px=60、modules=["clock"]），注入 `Enter,5×Down,Enter,Escape` | `CONFIG_LOADED theme=light`→`EDIT theme value=dark`→`FOCUS row=5`→`SETTINGS_SAVED`→`SETTINGS_SAVE_OK`→`QUIT` rc=0；重载 run `CONFIG_LOADED theme=dark`（真解析器复验）；文件 `schema_version=2`、height_px=60/modules 保真 | pass |

`verdict.txt`：**T54-HARNESS PASS**（四阶段全 pass）。

## 5. 偏差与如实记录

- Save 行在索引 5（第 6 行）：保存键序为 Enter+**5×Down**+Enter+Escape，
  与计划字面"6×Down"差一次（6 次会落到 Quit 行）。
- 无可解析配置路径时 Save 令牌为 `SETTINGS_SAVE_ERR kind=no-path`
  （spec 未列举；语义是"本会话没有任何持久化目标"）。
- 摸排期修复两处实现 bug（均为本批内闭环）：shm 小端 Xrgb8888 字节序
  B,G,R（曾整窗 R/B 互换）；空注入脚本睡眠合计 -0.0 的日志格式。
- apply-to-panel 回路属 T5.5：本批 Save 即令牌，不触碰运行中的 panel。
