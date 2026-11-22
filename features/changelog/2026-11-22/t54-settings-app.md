# 2026-11-22 T5.4 m0-settings：xdg toplevel 设置窗（自绘 + 单例 + en/zh_CN + 原子保存）

- Commit: 本批
- Scope: `crates/m0-settings`（新 crate：`src/main.rs`/`window.rs`/`seat.rs`/
  `view.rs`/`model.rs`/`messages.rs`/`apply.rs`/`input.rs`/`singleton.rs` +
  `model_tests.rs`/`view_tests.rs`）、根 `Cargo.toml`（members + workspace
  deps `sys-locale`/`icu_locale_fallback`/`icu_locale_core`）、
  `scripts/t54-settings.sh`（新 harness）、
  `docs/evidence/0019-t54-settings/`、
  `docs/verification/2026-11-22-t54-settings-app.md`

## What & Why

- 设置窗按计划走 **xdg-shell toplevel**（app_id `m0-settings`，480x420），
  渲染不引 slint：sctk 0.19.2（`xkbcommon` feature，与 launcher 同款）+
  双 slot wl_shm 自绘，文本全部经 T5.3 `text-core`（CJK 优先回退链，
  zh_CN 标签真实成形）。调色板按注释约定复制 m0-panel `theme::DARK`
  而非依赖 m0-panel（设置窗不得耦合面板 crate）。
- 行序 `[Theme, PanelHeight, PanelPosition, Hour12, Animations, Save,
  Quit]`；纯 reducer（`model.rs::key_action`）产出
  `SETTINGS_FOCUS row=N`/`SETTINGS_EDIT row=… value=…`/`SETTINGS_SAVED`/
  `SETTINGS_QUIT` 稳定令牌，Enter/Space 激活、Up/Down/Tab 环移、
  Esc 退出、Left/Right 仅在高度行 ±4px（clamp 24..96）。
- 单例沿用 ADR 0007 dbus-name 模式：映射窗口**之前**以 DoNotQueue 抢
  `org.m0.Settings`，第二实例打 `SETTINGS_SINGLETON_EXIT` 退 0；无
  session bus 降级为 `SETTINGS_SINGLETON_DEGRADED reason=no-session-bus`
  照常开窗（zbus default-on，与 panel 依赖姿态一致）。
- i18n：`M0_LANG`/OS locale → icu `LocaleFallbacker` 主链 + 语言子标签
  次级回退（zh-Hant-TW→zh），目录 en/zh_CN 双语全覆盖（`all_ids`
  测试锁完整性）；`SETTINGS_START lang=en|zh-cn fonts=N` 留痕。
- 保存仅经 config-core `io::save`（temp+fsync+rename 原子写，
  FutureVersion 拒写）；`edits_to_config` 把结果钉到
  `CURRENT_SCHEMA_VERSION`——无配置文件时 base 是内存默认
  （schema_version 0），首次保存必须落成新 v2 文档而不是
  `kind=unknown` 失败。日志只出 `SETTINGS_SAVE_OK path=`/
  `SETTINGS_SAVE_ERR kind=`，永不回显内容。

## Evidence

- `docs/evidence/0019-t54-settings/`：verdict.txt（`T54-HARNESS PASS`，
  singleton/keys/i18n/save 四阶段）、settings-en.png / settings-zh-CN.png
  （PIL 审计：双语窗体墨迹、焦点条、en/zh 差异 896px）、save.log +
  save-config-after.toml（light→dark 落盘、schema v2、未动字段保真）+
  save-reload.log（重载解析）、deps-tree.txt（无 slint）、unit-tests.txt
- `docs/verification/2026-11-22-t54-settings-app.md`：46 单测 + release
  构建 + harness 四阶段判定明细

## Notes

- 键序偏差如实记录：行序决定 Save 在第 6 行，保存阶段注入
  `Enter,5×Down,Enter,Escape`（计划文案的字面 6×Down 会越过 Save 行）。
- `SETTINGS_SAVE_ERR kind=no-path`：无任何可解析配置路径（HOME 亦缺）
  时 Save 行的专用令牌；正常路径下不会出现。
- harness 摸排中修掉两处真 bug：shm Xrgb8888 小端字节序须写 B,G,R
  （此前 R/B 互换在真合成器下整窗反色）；`total_sleep` 空脚本求和
  得 -0.0 会打 `sleep=-0.00s`。
- 字体选择 `pick_fonts` 用家族边界匹配（"NotoSansCJK" 命中 CJK 层但
  不得落进 "NotoSans" 层），层内按粗体/斜体标记数升序取 Regular 切。
- text-core 顺手修一行 clippy（`then(||…)`→`then_some`，1.97 新 lint），
  无行为变化；Apply-to-panel 属 T5.5，本批保存即令牌。
