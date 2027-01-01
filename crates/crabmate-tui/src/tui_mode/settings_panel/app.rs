//! LaneApp 的设置面板接线（`settings_panel.rs` 的子模块，压住面板文件行数门禁）：
//! 开/关面板、面板按键分发、每帧内容构建、保存请求下发与保存结果回写。

use crossterm::event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

use crabmate_client_api::secrets::{KEYRING_SERVICE, SecretSlot};

use super::super::LaneApp;
use super::super::palette::Palette;
use super::super::render::overlay;
use super::super::settings::{LlmSave, McpSave, PersistedSettings, PrefsSave, STORE_ON};
use super::super::state::LineKind;
use super::super::worker::WorkerJob;
use super::field_label;
use super::{
    ConnectionFacts, FieldAction, FieldId, LanePos, NoticeLevel, PanelContent, PanelCtx,
    PanelEffect, SaveGroup, SettingsPanel,
};

impl LaneApp<'_> {
    /// 打开设置面板（`/settings` / F2）。回合进行中打开为只读并提示；
    /// 持久层快照尚未拉到（如启动时拉取失败）时借机重试一次。
    pub(crate) fn open_settings(&mut self) {
        let read_only = self.st.running();
        let mut panel = SettingsPanel::new(read_only);
        // API 密钥"已设"判定：本进程 override（CLI/env）非空，或钥匙串该槽有值。
        let override_set = self
            .overrides
            .api_key
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        let key_set = override_set
            || (!self.no_keyring && keyring_slot_has(SecretSlot::ClientLlm.keyring_account()));
        panel.set_secret_set(key_set);
        self.panel = Some(panel);
        // 快照还没拉到就借机重试；另外 MCP 那次 GET 单独失败过（不是 404）也重来一次 ——
        // 否则启动时一次网络抖动会让 MCP 分区整会话不可编辑，还提示成「版本过旧」。
        let mcp_retry = self.persisted.as_ref().is_some_and(|p| p.mcp_fetch_failed);
        if self.persisted.is_none() || mcp_retry {
            self.load_user_settings();
        }
        if read_only {
            self.st
                .push_line(LineKind::System, "回合进行中：设置面板只读，结束后自动解锁");
        }
    }

    /// 启动时 user-data 快照结果：成功更新持久层；失败仅当设置面板打开时提示
    /// （启动静默拉取失败不打扰；面板打开会重试加载）。
    pub(crate) fn on_user_data(&mut self, result: Result<PersistedSettings, String>) {
        match result {
            Ok(persisted) => {
                // 主题只读自 Desktop user-data：启动一次，之后不变（切换需重启生效）。
                self.st
                    .set_palette(Palette::resolve(persisted.theme.as_deref()));
                self.persisted = Some(persisted);
            }
            Err(e) => {
                if self.panel.is_some() {
                    self.st.push_line(
                        LineKind::System,
                        &format!("拉取 user-data 设置失败：{e}（回退 override 与 serve 默认）"),
                    );
                }
            }
        }
    }

    /// 面板打开期间的全部分发（在 approval / Ctrl+C 之后调用）。
    pub(crate) fn on_settings_key(&mut self, key: KeyEvent) {
        let effect = {
            let Some(panel) = self.panel.as_mut() else {
                return;
            };
            let ctx = PanelCtx {
                overrides: &self.overrides,
                persisted: self.persisted.as_ref(),
                serve_defaults: self.st.serve_defaults.as_ref(),
                // 按键处理只读三层合成与二值开关的可编辑性，不读连接事实。
                conn: None,
                pal: &self.st.palette,
            };
            panel.handle_key(&key, &ctx)
        };
        match effect {
            PanelEffect::None => {}
            PanelEffect::Close => {
                self.panel = None;
            }
            PanelEffect::Save {
                llm,
                prefs,
                secret,
                store,
                mcp,
            } => self.submit_settings_save(*llm, *prefs, secret, store, *mcp),
        }
    }

    /// 面板当前帧内容（供 render 画全屏浮层）；面板未打开返回 `None`。
    ///
    /// `&mut self` 而不是 `&self`：这一帧顺手把**行归属**记进面板（`remember_frame`），
    /// 鼠标命中用的就是屏幕上这一份 —— 事后重算会点偏（见 `RowOwner`）。
    ///
    /// `pos` 是外壳每帧交下来的「第几条 / 共几条」：单条 lane 无权知道全局有几条
    /// （见 `docs/design/tui_multi_server.md` §4.2），所以在绘制入口一路传进来。
    pub(crate) fn settings_content(&mut self, width: usize, pos: LanePos) -> Option<PanelContent> {
        self.panel.as_ref()?;
        // 连接栏的值先算：`conn_facts` 借整只 `self`，之后再取面板的可变借用。
        let facts = self.conn_facts(pos);
        let panel = self.panel.as_mut()?;
        let ctx = PanelCtx {
            overrides: &self.overrides,
            persisted: self.persisted.as_ref(),
            serve_defaults: self.st.serve_defaults.as_ref(),
            conn: Some(&facts),
            pal: &self.st.palette,
        };
        let content = panel.content(&ctx, width);
        panel.remember_frame(width, &content.row_owner);
        Some(content)
    }

    /// 面板打开时的鼠标分发：滚轮 = ↑↓，左键 = 点导航 / 点字段 / 点主题候选。
    ///
    /// 只认 `Down(Left)` 与两个滚轮方向：`Up` / `Drag` 在面板里没有语义
    /// （分隔线拖拽在浮层打开时已被 `mouse.rs` 结束并落盘）。
    pub(crate) fn on_settings_mouse(&mut self, ev: MouseEvent) {
        match ev.kind {
            MouseEventKind::ScrollUp => self.settings_scroll(true),
            MouseEventKind::ScrollDown => self.settings_scroll(false),
            MouseEventKind::Down(MouseButton::Left) => self.settings_click(ev.column, ev.row),
            _ => {}
        }
    }

    fn settings_scroll(&mut self, up: bool) {
        if let Some(panel) = self.panel.as_mut() {
            panel.scroll_row(up);
        }
    }

    /// 左键点击：先按**当前这一帧的排版宽度**取行归属，再交给 `SettingsPanel::click`。
    ///
    /// 宽度不一致（刚 resize、还没重绘）时直接放弃：那份映射描述的是上一屏，
    /// 用一个过期的「第 r 行是谁」去改状态，正是这类功能最容易出的错。
    fn settings_click(&mut self, column: u16, row: u16) {
        let (width, height) = self.last_size;
        let area = Rect::new(0, 0, width, height);
        let content_width = overlay::settings_panel_content_width(area);
        let hit = self.panel.as_ref().and_then(|panel| {
            let rows = panel.frame_rows_for(content_width)?;
            super::mouse::hit(area, rows, column, row)
        });
        let Some(hit) = hit else {
            return;
        };
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        // 与 `on_settings_key` 用同一份 ctx：点击只读三层合成与可编辑性，
        // 不读连接事实（那一栏是只读展示，没有可点的语义）。
        let ctx = PanelCtx {
            overrides: &self.overrides,
            persisted: self.persisted.as_ref(),
            serve_defaults: self.st.serve_defaults.as_ref(),
            conn: None,
            pal: &self.st.palette,
        };
        // 关闭仍走 Esc / F6、保存仍走 F2：底栏不是按钮，点击不产生 effect。
        panel.click(hit, &ctx);
    }

    /// 面板「连接」栏读的事实：本连接的 `api_base` / lane 名与序号 / Bearer 来源。
    ///
    /// 全部来自已有对象（`ServeClient` 的 `ConnectionConfig` + 左栏的 `label` + 外壳
    /// 每帧交下来的 [`LanePos`]）：面板不再自己推断任何一项，也就不会与左栏/真实连接漂移。
    fn conn_facts(&self, pos: LanePos) -> ConnectionFacts {
        let cfg = self.client.config();
        ConnectionFacts {
            api_base: cfg.api_base.clone(),
            label: self.label.clone(),
            pos,
            bearer: cfg.bearer_source,
        }
    }

    /// 保存请求：先同步落地 API 密钥（本机钥匙串，不进 serve user-data），再按 staged
    /// 分组下发 worker 任务（先 GET 再合并改自己管理的键再全量 PUT）。密钥环节失败
    /// （`--no-keyring` 或钥匙串不可用）时整单取消并复位在途标记，staged 保留可重试。
    fn submit_settings_save(
        &mut self,
        llm: LlmSave,
        prefs: PrefsSave,
        secret: FieldAction,
        store: FieldAction,
        mcp: McpSave,
    ) {
        if !secret.is_write() {
            self.dispatch_user_data_saves(llm, prefs, store, mcp);
            return;
        }
        if self.no_keyring {
            self.cancel_save_for_secret(
                "「--no-keyring」下不能写钥匙串：API 密钥保存已取消（其余改动保留，可按 S 重试）",
            );
            return;
        }
        let value = match &secret {
            FieldAction::Write(v) => v.clone(),
            FieldAction::Skip => None,
        };
        let account = SecretSlot::ClientLlm.keyring_account();
        match keyring_write(account, value.as_deref()) {
            Ok(()) => {
                self.on_secret_written(value.map(|s| s.trim().to_string()));
                self.dispatch_user_data_saves(llm, prefs, store, mcp);
            }
            Err(e) => {
                self.cancel_save_for_secret(&format!(
                    "API 密钥保存失败：{e}（未写入钥匙串；改动保留，可按 S 重试）"
                ));
            }
        }
    }

    /// API 密钥钥匙串写成功：同步 in-process override（写 = 新值，清 = None）、
    /// 清面板 staged 并更新「已设」显示。
    fn on_secret_written(&mut self, value: Option<String>) {
        let now_set = value
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        self.overrides.api_key = if now_set { value } else { None };
        if let Some(panel) = self.panel.as_mut() {
            panel.secret_saved(now_set);
        }
        if now_set {
            self.st.push_line(
                LineKind::System,
                "模型 API 密钥已写入本机钥匙串（随对话发送；serve 无服务端 API_KEY 时生效）",
            );
        } else {
            self.st.push_line(
                LineKind::System,
                "模型 API 密钥已清除（未设时将跟随 serve）",
            );
        }
    }

    /// 密钥环节失败：**一组都不下发**，所以四组的在途标记全部复位（不只是 llm/prefs）。
    ///
    /// 这里漏一组就是死锁：`is_saving()` 恒真 → `handle_key` 在它那里提前返回，连
    /// Esc / F6 都关不掉面板。staged 保留，改好后可按 S 重试。
    fn cancel_save_for_secret(&mut self, msg: &str) {
        self.st.push_line(LineKind::System, msg);
        if let Some(panel) = self.panel.as_mut() {
            panel.cancel_all_saves();
            panel.set_note(
                "保存取消：改动保留，可按 S 重试".to_string(),
                NoticeLevel::Error,
            );
        }
    }

    /// 下发 llm/prefs 两组保存任务（密钥已先行落地）。worker 已退出导致发送失败时复位
    /// 在途标记，面板保留改动可重试，避免卡在"保存中"。
    fn dispatch_user_data_saves(
        &mut self,
        llm: LlmSave,
        prefs: PrefsSave,
        store: FieldAction,
        mcp: McpSave,
    ) {
        let llm_pending = llm.any();
        let prefs_pending = prefs.any();
        let store_pending = store.is_write();
        let mcp_pending = mcp.any();
        // 四组各自下发；无改动的组不发任务（视为成功）。
        let llm_ok = self.send_group(llm_pending, WorkerJob::SaveLlm(llm));
        let prefs_ok = self.send_group(prefs_pending, WorkerJob::SavePrefs(prefs));
        let store_ok = self.send_group(store_pending, WorkerJob::SaveStore(store_is_on(&store)));
        let mcp_ok = self.send_group(mcp_pending, WorkerJob::SaveMcp(mcp));
        if !(llm_ok && prefs_ok && store_ok && mcp_ok) {
            self.on_save_dispatch_failure();
            return;
        }
        if llm_pending || prefs_pending || store_pending || mcp_pending {
            self.st
                .push_line(LineKind::System, "正在保存设置到 serve user-data…");
        }
    }

    /// 只在「该组有改动」时下发；返回该组是否算成功（无改动的组恒为成功）。
    fn send_group(&self, pending: bool, job: WorkerJob) -> bool {
        !pending || self.job_tx.send(job).is_ok()
    }

    /// worker 已退出导致下发失败：复位**全部**在途标记、保留 staged 可重试。
    ///
    /// 不复位「已经 send 成功的那几组」是错的：通道关闭只发生在 worker 线程结束时，
    /// 那时先发出去的任务同样不会执行，回包也永远不会来 —— 留着标记就是等死锁。
    fn on_save_dispatch_failure(&mut self) {
        self.st.push_line(
            LineKind::System,
            "设置保存失败：worker 已退出（改动保留，可重试）",
        );
        if let Some(panel) = self.panel.as_mut() {
            panel.cancel_all_saves();
        }
    }

    /// 保存请求被 worker 取消（Ctrl+C / 退出）：正常回包不会再来，标记必须清掉。
    ///
    /// 与 [`Self::on_save_dispatch_failure`] 分开只是因为提示措辞不同（一个说 worker
    /// 没了，一个说被中断）；复位动作是同一个 —— 面板不在乎原因，只在乎「还有人在等吗」。
    pub(crate) fn on_settings_save_interrupted(&mut self) {
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        panel.cancel_all_saves();
        panel.set_note(
            "保存被中断：改动保留，可按 S 重试".to_string(),
            NoticeLevel::Warn,
        );
    }

    /// llm-overrides 保存结果：成功 → 内存持久层同样更新 + 清本地 override + 面板落地。
    pub(crate) fn on_settings_saved_llm(&mut self, result: Result<LlmSave, String>) {
        match result {
            Ok(save) => {
                self.persisted
                    .get_or_insert_with(PersistedSettings::default)
                    .apply_llm_saved(&save);
                if save.model.is_write() {
                    self.overrides.model = None;
                }
                if save.api_base.is_write() {
                    self.overrides.api_base = None;
                }
                // 思考模式：面板里改的值落地后同样清掉状态栏开关留下的 override —— 但只在
                // 「刚保存的就是它」时清。连点两下开关时第一枪的回包会晚于第二枪的意图，
                // 无脑清会把状态行退回旧值（看着像「点两次只生效一次」）。
                super::super::status_thinking::clear_intent_if_saved(
                    &mut self.overrides.thinking,
                    &save,
                );
                let names = llm_saved_names(&save);
                self.st.push_line(
                    LineKind::System,
                    &format!(
                        "设置已保存：{}（serve user-data；本进程 override 已清除）",
                        names.join("、")
                    ),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Llm, true);
                    panel.set_note("已保存到 serve user-data".to_string(), NoticeLevel::Ok);
                }
            }
            Err(e) => {
                self.st.push_line(
                    LineKind::System,
                    &format!("保存模型设置失败：{e}（面板保留改动，可按 S 重试）"),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Llm, false);
                    panel.set_note(
                        "保存失败：改动保留，按 S 重试".to_string(),
                        NoticeLevel::Error,
                    );
                }
            }
        }
    }

    /// prefs 保存结果（同 llm 侧语义）。
    pub(crate) fn on_settings_saved_prefs(&mut self, result: Result<PrefsSave, String>) {
        match result {
            Ok(save) => {
                self.persisted
                    .get_or_insert_with(PersistedSettings::default)
                    .apply_prefs_saved(&save);
                if save.role.is_write() {
                    self.overrides.agent_role = None;
                }
                if save.session_mode.is_write() {
                    self.overrides.session_mode = None;
                }
                // 主题：持久层已更新，立即按新值重解析配色（`CM_TUI_THEME` 覆盖仍优先，
                // 由 `Palette::resolve` 内部判定）。先取 clone 再改 `st`，避开借用冲突。
                if save.theme.is_write() {
                    let theme = self.persisted.as_ref().and_then(|p| p.theme.clone());
                    self.st.set_palette(Palette::resolve(theme.as_deref()));
                }
                let names = prefs_saved_names(&save);
                self.st.push_line(
                    LineKind::System,
                    &format!(
                        "设置已保存：{}（serve user-data；本进程 override 已清除）",
                        names.join("、")
                    ),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Prefs, true);
                    panel.set_note("已保存到 serve user-data".to_string(), NoticeLevel::Ok);
                }
            }
            Err(e) => {
                self.st.push_line(
                    LineKind::System,
                    &format!("保存会话设置失败：{e}（面板保留改动，可按 S 重试）"),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Prefs, false);
                    panel.set_note(
                        "保存失败：改动保留，按 S 重试".to_string(),
                        NoticeLevel::Error,
                    );
                }
            }
        }
    }

    /// MCP 标量保存结果：成功 → 内存持久层同步更新 + 面板落地；失败保留 staged。
    pub(crate) fn on_settings_saved_mcp(&mut self, result: Result<McpSave, String>) {
        match result {
            Ok(save) => {
                self.persisted
                    .get_or_insert_with(PersistedSettings::default)
                    .apply_mcp_saved(&save);
                self.st.push_line(
                    LineKind::System,
                    "MCP 设置已保存（全局开关 / 工具超时；服务器清单仍在 Desktop/Web 编辑）",
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Mcp, true);
                    panel.set_note("MCP 设置已保存".to_string(), NoticeLevel::Ok);
                }
            }
            Err(e) => {
                self.st.push_line(
                    LineKind::System,
                    &format!("保存 MCP 设置失败：{e}（面板保留改动）"),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Mcp, false);
                    panel.set_note("保存失败：改动保留".to_string(), NoticeLevel::Error);
                }
            }
        }
    }

    /// 会话存储切换结果：成功即把本地已知值改成新值（面板行、状态都读它），
    /// 失败保留 staged 供重试。
    ///
    /// 本地值必须跟着改：这个开关不在 user-data 快照里，`persisted` 更新不了它 ——
    /// 不写回 `serve_defaults` 的话，保存成功后行会退回旧值，看起来像没生效。
    pub(crate) fn on_settings_saved_store(&mut self, result: Result<bool, String>) {
        match result {
            Ok(sqlite) => {
                self.st
                    .serve_defaults
                    .get_or_insert_with(Default::default)
                    .conversation_store_sqlite_active = Some(sqlite);
                self.st.push_line(
                    LineKind::System,
                    &format!(
                        "会话存储已切换：{}（serve 侧生效；Desktop/Web 设置页看到同一个开关）",
                        if sqlite { "SQLite" } else { "文件存储" }
                    ),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Store, true);
                    panel.set_note("会话存储已切换".to_string(), NoticeLevel::Ok);
                }
            }
            Err(e) => {
                self.st.push_line(
                    LineKind::System,
                    &format!("切换会话存储失败：{e}（面板保留改动）"),
                );
                if let Some(panel) = self.panel.as_mut() {
                    panel.save_group_result(SaveGroup::Store, false);
                    panel.set_note("切换失败：改动保留".to_string(), NoticeLevel::Error);
                }
            }
        }
    }
}

/// 会话存储 switch 动作 → 请求体里的 `sqlite` 布尔（只有 `Write(Some("on"))` 是 true）。
fn store_is_on(action: &FieldAction) -> bool {
    matches!(action, FieldAction::Write(Some(v)) if v.trim() == STORE_ON)
}

fn llm_saved_names(save: &LlmSave) -> Vec<&'static str> {
    let mut v = Vec::new();
    if save.model.is_write() {
        v.push(field_label(FieldId::Model));
    }
    if save.api_base.is_write() {
        v.push(field_label(FieldId::ApiBase));
    }
    if save.temperature.is_write() {
        v.push(field_label(FieldId::Temperature));
    }
    if save.context_tokens.is_write() {
        v.push(field_label(FieldId::ContextTokens));
    }
    if save.thinking.is_write() {
        v.push(field_label(FieldId::ThinkingMode));
    }
    v
}

fn prefs_saved_names(save: &PrefsSave) -> Vec<&'static str> {
    let mut v = Vec::new();
    if save.role.is_write() {
        v.push(field_label(FieldId::Role));
    }
    if save.session_mode.is_write() {
        v.push(field_label(FieldId::SessionMode));
    }
    if save.tool_cache.is_write() {
        v.push(field_label(FieldId::ToolCache));
    }
    if save.theme.is_write() {
        v.push(field_label(FieldId::Theme));
    }
    v
}

/// 钥匙串槽位是否已有可读非空值（无默认 store / 无条目 / 空白都算"未设"）。
fn keyring_slot_has(account: &str) -> bool {
    keyring_read(account).is_some()
}

/// 读钥匙串条目（service 与桌面壳一致：`com.crabmate.credentials`）；不可用/空返回 `None`。
fn keyring_read(account: &str) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, account).ok()?;
    let raw = entry.get_password().ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 写 / 清钥匙串条目：`Some(v)` 写密码；`None` 删除（条目本就不存在视为成功清除）。
/// `Err`（钥匙串不可用等）交给调用方提示并保留 staged 供重试。
fn keyring_write(account: &str, value: Option<&str>) -> Result<(), String> {
    let entry =
        keyring::Entry::new(KEYRING_SERVICE, account).map_err(|e| format!("钥匙串不可用：{e}"))?;
    match value {
        Some(v) => entry.set_password(v).map_err(|e| format!("写入失败：{e}")),
        None => match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("删除失败：{e}")),
        },
    }
}
