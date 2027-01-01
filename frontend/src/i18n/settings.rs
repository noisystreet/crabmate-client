use crabmate_client_api::keymap::IntentKind;

use super::Locale;

/// 已保存密钥的输入框掩码占位（各语言一致，故不接 `Locale`）。
///
/// MCP 远端 Bearer、GitHub client id、Web API Bearer 三处共用：既统一取值，
/// 也统一语义——**仅当已保存时**才显示掩码，未保存留空（掩码会让人误以为已配置）。
pub const SECRET_MASK_PLACEHOLDER: &str = "••••••••";

// --- 设置页 ---

pub fn settings_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "设置",
        Locale::En => "Settings",
    }
}

pub fn settings_nav_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "设置分区导航",
        Locale::En => "Settings sections",
    }
}

pub fn settings_badge_local(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "本机",
        Locale::En => "Local",
    }
}

pub fn settings_close(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "关闭",
        Locale::En => "Close",
    }
}

pub fn settings_save_all(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "保存全部",
        Locale::En => "Save all",
    }
}

/// 立即落盘区块的标注：说明该区块改动即时生效，不需要点「保存全部」。
///
/// 设置页里有两套保存语义并存：多数区块是草稿 + 顶栏「保存全部」，
/// 而少量区块（自带保存按钮 / 开关即写 / 防抖自动 PUT）改完立即落盘。
/// 不标注会让用户以为它们也被「保存全部」覆盖。
pub fn settings_applies_immediately(l: Locale) -> String {
    match l {
        Locale::ZhHans => format!("即时生效，无需点「{}」。", settings_save_all(l)),
        Locale::En => format!(
            "Applies immediately; no need to click {}.",
            settings_save_all(l)
        ),
    }
}

pub fn settings_discard_changes(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "放弃更改",
        Locale::En => "Discard",
    }
}

/// 关闭设置页 / 弹窗（存在未保存更改）前的确认文案。
pub fn settings_discard_unsaved_confirm(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "有未保存的更改。放弃更改并关闭？",
        Locale::En => "Discard unsaved changes and close?",
    }
}

pub fn settings_unsaved_badge(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "未保存",
        Locale::En => "Unsaved",
    }
}

pub fn settings_save_all_ok(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已保存全部设置",
        Locale::En => "All settings saved",
    }
}

pub fn settings_nothing_to_save(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "没有需要保存的更改",
        Locale::En => "No changes to save",
    }
}

pub fn settings_block_language(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "界面语言",
        Locale::En => "Interface language",
    }
}

pub fn settings_lang_zh(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "简体中文",
        Locale::En => "Chinese (Simplified)",
    }
}

pub fn settings_lang_en(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "English",
        Locale::En => "English",
    }
}

pub fn settings_block_theme(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "主题",
        Locale::En => "Theme",
    }
}

pub fn settings_theme_system(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "跟随系统",
        Locale::En => "System",
    }
}

pub fn settings_theme_crabmate_dark(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "CrabMate 深色",
        Locale::En => "CrabMate Dark",
    }
}

pub fn settings_theme_crabmate_light(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "CrabMate 浅色",
        Locale::En => "CrabMate Light",
    }
}

pub fn settings_theme_material_dark(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Material 深色",
        Locale::En => "Material Dark",
    }
}

pub fn settings_theme_high_contrast_dark(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "高对比度深色",
        Locale::En => "High contrast dark",
    }
}

pub fn settings_theme_shadcn_dark(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Shadcn 深色",
        Locale::En => "Shadcn Dark",
    }
}

pub fn settings_theme_shadcn_light(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Shadcn 浅色",
        Locale::En => "Shadcn Light",
    }
}

pub fn settings_theme_preset_label(l: Locale, slug: &str) -> &'static str {
    match slug {
        "system" => settings_theme_system(l),
        "crabmate-dark" => settings_theme_crabmate_dark(l),
        "crabmate-light" => settings_theme_crabmate_light(l),
        "material-dark" => settings_theme_material_dark(l),
        "high-contrast-dark" => settings_theme_high_contrast_dark(l),
        "shadcn-dark" => settings_theme_shadcn_dark(l),
        "shadcn-light" => settings_theme_shadcn_light(l),
        _ => settings_theme_shadcn_light(l),
    }
}

pub fn settings_block_bg(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "页面背景",
        Locale::En => "Page background",
    }
}

pub fn settings_bg_glow(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "显示背景光晕",
        Locale::En => "Show background glow",
    }
}

pub fn settings_block_chat_transcript(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "对话",
        Locale::En => "Chat",
    }
}

pub fn settings_show_turn_context_inject(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "显示每轮上下文注入与压缩信息",
        Locale::En => "Show per-turn context inject and compression info",
    }
}

pub fn settings_block_web_api_bearer(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "Web API 共享密钥",
        Locale::En => "Web API shared secret",
    }
}

pub fn settings_web_api_bearer_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "共享密钥",
        Locale::En => "Shared secret",
    }
}

pub fn settings_web_api_bearer_save(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "保存",
        Locale::En => "Save",
    }
}

pub fn settings_web_api_bearer_saved(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已保存；正在重新拉取状态…",
        Locale::En => "Saved; refreshing status…",
    }
}

pub fn settings_web_api_bearer_saved_browser_insecure(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "已保存（本浏览器弱持久化：明文 localStorage）。正式使用请用 Desktop / Android 壳。"
        }
        Locale::En => {
            "Saved (weakly persisted in this browser as plaintext localStorage). Prefer the official shell."
        }
    }
}

pub fn settings_web_api_bearer_cleared(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已清除本浏览器中的 Web Bearer",
        Locale::En => "Cleared Web Bearer in this browser",
    }
}

/// 空输入点保存 = 清除：清掉后需重新拿到服务端密钥才能连远端 `serve`，故先确认。
pub fn settings_web_api_bearer_clear_confirm(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "输入框为空即视为清除本机 Web Bearer；清除后需重新填入服务端密钥才能连接远端 serve。"
        }
        Locale::En => {
            "An empty field clears the local Web Bearer; you will need the server token again to reach a remote serve."
        }
    }
}

pub fn settings_web_api_bearer_clear_ok(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "清除",
        Locale::En => "Clear",
    }
}

pub fn settings_web_api_bearer_status_set(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已配置",
        Locale::En => "Set",
    }
}

pub fn settings_web_api_bearer_status_unset(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "未配置",
        Locale::En => "Not set",
    }
}

pub fn settings_block_llm(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "当前主模型",
        Locale::En => "Primary model",
    }
}

pub fn settings_block_executor_llm(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "当前执行器模型（可选）",
        Locale::En => "Executor model (optional)",
    }
}

pub fn settings_label_saved_model_pick(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已保存模型",
        Locale::En => "Saved model",
    }
}

pub fn settings_saved_model_pick_placeholder(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "请选择列表中的一项…",
        Locale::En => "Pick an entry…",
    }
}

pub fn settings_label_temperature(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "温度（temperature）",
        Locale::En => "Temperature (temperature)",
    }
}

pub fn settings_label_llm_thinking_mode(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模型思考模式（thinking）",
        Locale::En => "Model thinking mode (thinking)",
    }
}

pub fn settings_thinking_mode_on(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "开启（请求启用 thinking）",
        Locale::En => "On (request thinking enabled)",
    }
}

pub fn settings_thinking_mode_off(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "关闭（请求禁用 thinking）",
        Locale::En => "Off (request thinking disabled)",
    }
}

pub fn settings_err_thinking_mode_invalid(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "思考模式须为 server、on 或 off",
        Locale::En => "Thinking mode must be server, on, or off",
    }
}

pub fn settings_ph_temperature(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "0 到 2，留空使用服务端默认值",
        Locale::En => "0 to 2, leave empty for server default",
    }
}

pub fn settings_err_context_tokens_invalid(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "上下文长度须为非负整数",
        Locale::En => "Context length must be a non-negative integer",
    }
}

pub fn settings_err_context_tokens_range(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "上下文长度过大（上限 10000000）",
        Locale::En => "Context length too large (max 10000000)",
    }
}

pub fn settings_err_temperature_invalid(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "温度格式无效，请输入数字（例如 0.7）",
        Locale::En => "Invalid temperature format; enter a number (for example 0.7)",
    }
}

pub fn settings_err_temperature_range(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "温度必须在 0 到 2 之间",
        Locale::En => "Temperature must be between 0 and 2",
    }
}

// --- 设置页面 ---

pub fn settings_back(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "返回",
        Locale::En => "Back",
    }
}

pub fn settings_back_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "返回对话",
        Locale::En => "Back to chat",
    }
}

pub fn settings_block_shortcuts(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "键盘",
        Locale::En => "Keyboard",
    }
}

pub fn settings_section_connection_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "连接",
        Locale::En => "Connection",
    }
}

pub fn settings_section_connection_desc(_l: Locale) -> &'static str {
    ""
}

pub fn settings_connection_new_window_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "多连接",
        Locale::En => "Multiple connections",
    }
}

pub fn settings_connection_new_window(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "新建连接窗口",
        Locale::En => "New connection window",
    }
}

pub fn settings_connection_new_window_hint(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "新窗口从连接页开始，连哪台 serve 在那边选。一个窗口一条连接，互不影响。",
        Locale::En => {
            "The new window starts on the connect page, so pick the serve there. One connection per window."
        }
    }
}

pub fn settings_section_appearance_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "外观与界面",
        Locale::En => "Appearance & Interface",
    }
}

pub fn settings_section_appearance_desc(_l: Locale) -> &'static str {
    ""
}

pub fn settings_section_llm_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模型配置",
        Locale::En => "Models",
    }
}

pub fn settings_section_llm_desc(_l: Locale) -> &'static str {
    ""
}

pub fn settings_section_tools_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "工具",
        Locale::En => "Tools",
    }
}

pub fn settings_section_tools_desc(_l: Locale) -> &'static str {
    ""
}

pub fn settings_block_session_storage(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "会话存储",
        Locale::En => "Session storage",
    }
}

pub fn settings_block_session_typography(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "界面与聊天排版",
        Locale::En => "UI & chat typography",
    }
}

pub fn settings_session_ui_font_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "界面字体",
        Locale::En => "UI font",
    }
}

pub fn settings_session_chat_font_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "聊天消息与输入框字体",
        Locale::En => "Chat message & composer font",
    }
}

pub fn settings_session_chat_font_size_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "聊天区字号",
        Locale::En => "Chat font size",
    }
}

pub fn settings_session_chat_font_size_decrease(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "减小聊天区字号",
        Locale::En => "Decrease chat font size",
    }
}

pub fn settings_session_chat_font_size_increase(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "增大聊天区字号",
        Locale::En => "Increase chat font size",
    }
}

pub fn settings_session_font_slug_label(l: Locale, slug: &str) -> &'static str {
    match slug {
        "default" => match l {
            Locale::ZhHans => "主题默认",
            Locale::En => "Theme default",
        },
        "dm_sans" => "DM Sans",
        "system" => match l {
            Locale::ZhHans => "系统无衬线",
            Locale::En => "System UI sans-serif",
        },
        "roboto" => "Roboto",
        "serif" => match l {
            Locale::ZhHans => "衬线体",
            Locale::En => "Serif",
        },
        "jetbrains" => "JetBrains Mono",
        "mono_system" => match l {
            Locale::ZhHans => "系统等宽",
            Locale::En => "System monospace",
        },
        _ => match l {
            Locale::ZhHans => "主题默认",
            Locale::En => "Theme default",
        },
    }
}

pub fn settings_section_session_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "会话",
        Locale::En => "Session",
    }
}

pub fn settings_section_session_desc(_l: Locale) -> &'static str {
    ""
}

pub fn settings_session_sqlite_toggle_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "使用 SQLite 保存会话",
        Locale::En => "Persist sessions with SQLite",
    }
}

pub fn settings_session_sqlite_unconfigured_hint(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "服务端未配置 SQLite 会话存储",
        Locale::En => "SQLite session storage is not configured on the server",
    }
}

pub fn settings_session_switch_busy(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "正在切换…",
        Locale::En => "Switching…",
    }
}

pub fn settings_tools_readonly_ttl_block_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "只读命令结果缓存",
        Locale::En => "Read-only command result cache",
    }
}

pub fn settings_tools_readonly_ttl_cache_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "跟随服务端 TTL 缓存",
        Locale::En => "Follow server TTL cache",
    }
}

pub fn settings_section_shortcuts_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "快捷键",
        Locale::En => "Keyboard Shortcuts",
    }
}

pub fn settings_section_shortcuts_desc(_l: Locale) -> &'static str {
    ""
}

/// 快捷键条目的**动作名**（键位由 `keymap_label` 从共享表渲染，本函数只给措辞）。
///
/// 返回空串 = 这个动作在本端没有措辞，调用方据此跳过。只覆盖 Desktop 已接线的那些
/// （`app::shell::hotkeys::implemented` 为真的）；补新键时在这里加词，说明栏会自动跟上。
pub fn shortcut_action(l: Locale, kind: IntentKind) -> &'static str {
    match l {
        Locale::ZhHans => shortcut_action_zh(kind),
        Locale::En => shortcut_action_en(kind),
    }
}

fn shortcut_action_zh(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::NextLane => "切下一条连接",
        IntentKind::PrevLane => "切上一条连接",
        IntentKind::GotoLane => "直达第 n 条连接",
        IntentKind::NextPendingApproval => "跳到在等审批的连接",
        IntentKind::ToggleView => "聊天 / 文件视图切换",
        _ => "",
    }
}

fn shortcut_action_en(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::NextLane => "next connection",
        IntentKind::PrevLane => "previous connection",
        IntentKind::GotoLane => "jump to connection n",
        IntentKind::NextPendingApproval => "jump to the connection awaiting approval",
        IntentKind::ToggleView => "toggle chat / file view",
        _ => "",
    }
}

pub fn settings_shortcuts_body(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => {
            "Esc：关闭最上层弹层（菜单、查找栏、设置等）。在输入框外按 End：滚动到对话底部。对话框打开时 Tab 在框内循环。"
        }
        Locale::En => {
            "Esc: close the top overlay (menus, find bar, settings, etc.). End (outside inputs): scroll chat to bottom. Tab cycles within an open dialog."
        }
    }
}

pub fn settings_saved_models_block_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已保存模型",
        Locale::En => "Saved models",
    }
}

pub fn settings_saved_models_empty(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "还没有已保存模型：点右上角「+」添加。",
        Locale::En => "No saved models yet: use the + button above.",
    }
}

pub fn settings_saved_models_remove(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "移除",
        Locale::En => "Remove",
    }
}

pub fn settings_models_delete_confirm(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "确定移除这条已保存模型吗？",
        Locale::En => "Remove this saved model preset?",
    }
}

/// 行内「确认移除」按钮（替代部分环境下无响应的 `window.confirm`）。
pub fn settings_models_delete_apply_btn(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "确认移除",
        Locale::En => "Confirm remove",
    }
}

/// 模型列表还没与服务端对齐过（水合未成功）就点了保存 —— 拒绝写入，免得拿空列表覆盖。
pub fn settings_models_presets_not_synced(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "尚未从服务器读到模型列表，本次未保存（请稍后重试）。",
        Locale::En => {
            "The model list has not been read from the server yet; nothing was saved (try again shortly)."
        }
    }
}

pub fn settings_models_add_open_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "打开添加已保存模型对话框",
        Locale::En => "Open dialog to add a saved model",
    }
}

pub fn settings_models_add_dialog_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "添加已保存模型",
        Locale::En => "Add saved model",
    }
}

pub fn settings_models_edit_dialog_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "编辑已保存模型",
        Locale::En => "Edit saved model",
    }
}

pub fn settings_models_edit_submit(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "保存修改",
        Locale::En => "Save changes",
    }
}

pub fn settings_models_row_edit_btn(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "编辑",
        Locale::En => "Edit",
    }
}

pub fn settings_models_row_edit_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "编辑此模型预设",
        Locale::En => "Edit this saved model preset",
    }
}

pub fn settings_models_row_enabled_short(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "启用",
        Locale::En => "On",
    }
}

pub fn settings_models_row_enabled_aria(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "启用或禁用此模型（禁用后不可选为当前主/执行器模型）",
        Locale::En => "Enable or disable this model (disabled models cannot be selected)",
    }
}

pub fn settings_models_preset_disabled_suffix(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "（已禁用）",
        Locale::En => " (disabled)",
    }
}

pub fn settings_models_label_name(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "显示名称",
        Locale::En => "Display name",
    }
}

pub fn settings_models_label_base_url(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "API Base URL",
        Locale::En => "API base URL",
    }
}

pub fn settings_models_label_model_id(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模型 ID",
        Locale::En => "Model ID",
    }
}

pub fn settings_models_ph_model_id(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "留空则与显示名称相同",
        Locale::En => "Leave empty to match display name",
    }
}

pub fn settings_models_label_api_key(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "模型 API 密钥（云端，可选；存本机钥匙串）",
        Locale::En => "Model API key (cloud, optional; device keyring)",
    }
}

/// 编辑已保存模型且本机已有该预设密钥时：提示留空保持不变。
pub fn settings_models_ph_api_key_keep(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已设置密钥，留空则保持不变",
        Locale::En => "Key already set; leave empty to keep it",
    }
}

pub fn settings_models_label_context_tokens(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "上下文长度（可选）",
        Locale::En => "Context length (optional)",
    }
}

pub fn settings_models_validation_required(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "请填写 Base URL 与显示名称。",
        Locale::En => "Please fill in base URL and display name.",
    }
}

pub fn settings_models_add_submit(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "加入列表",
        Locale::En => "Add to list",
    }
}

pub fn settings_models_cancel_form(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "取消",
        Locale::En => "Cancel",
    }
}

pub fn settings_models_ctx_line(l: Locale, ctx: &str) -> String {
    match l {
        Locale::ZhHans => format!("上下文 {ctx}"),
        Locale::En => format!("Context {ctx}"),
    }
}
