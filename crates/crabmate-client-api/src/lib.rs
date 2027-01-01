//! 多端 Client 共用纯逻辑（无 Tauri / `web-sys` / `reqwest` / `tokio`）。
//!
//! 见 `docs/design/client_shared_logic.md`（S1–S4 + hash 交接 + health JSON 子集）。

#![forbid(unsafe_code)]

pub mod ag_ui_parser;
pub mod approval;
pub mod auth;
pub mod autolink;
pub mod changelist;
pub mod chat_body;
pub mod chat_branch;
pub mod chat_export;
pub mod clarify_form;
pub mod client_llm_presets;
pub mod connection_scope;
pub mod connections;
pub mod context_axis;
pub mod conversation_messages;
pub mod conversation_state;
pub mod ctl;
pub mod expand;
pub mod external_link;
pub mod handoff;
pub mod health;
pub mod help;
pub mod keymap;
pub mod keymap_label;
pub mod lane_attach;
pub mod lane_phase;
pub mod lane_row;
pub mod layout_projection;
pub mod markdown_inline;
pub mod markdown_normalize;
pub mod message_card;
pub mod messages;
pub mod paths;
pub mod permission;
pub mod permission_intent;
pub mod prompt_tokens;
pub mod secrets;
pub mod serve_identity;
pub mod server_profile;
pub mod session_ensure;
pub mod session_mode;
pub mod session_model;
pub mod sessions;
pub mod setting_layer;
pub mod settings_input;
pub mod slash_args;
pub mod slash_caps;
pub mod slash_heads;
pub mod slash_menu;
pub mod slash_render;
pub mod sse_dispatch;
pub mod sse_frame;
pub mod status_shell;
pub mod theme_slug;
pub mod timeline_skill;
pub mod tool_card_input;
pub mod tool_display;
pub mod turn_lifecycle;
pub mod url;
pub mod user_data_write;
pub mod workspace;
pub mod workspace_git;
pub mod workspace_rel;

pub use ag_ui_parser::{format_user_error_with_meta, parse_ag_ui_line};
pub use approval::{
    ApprovalDecision, ApprovalDecisionApi, ChatApprovalRequestBody, CommandApprovalData,
    approval_session_id_is_valid,
};
pub use auth::{
    HEADER_AUTHORIZATION, HEADER_GITHUB_TOKEN, HEADER_X_API_KEY, github_token_header_value,
    web_api_credential_pair,
};
pub use chat_body::{
    ChatStreamCoreFields, build_chat_stream_core_body, insert_trimmed_str,
    llm_context_tokens_for_chat_body, llm_thinking_mode_for_chat_body,
    merge_chat_stream_core_fields, readonly_tool_ttl_cache_secs_for_chat_body,
    temperature_for_chat_body,
};
pub use chat_export::{
    EXPORT_MAX_PAGES, EXPORT_TOOL_SUMMARY_MAX_CHARS, ExportFormat, export_filename_stem,
    export_json, export_markdown, export_messages,
};
pub use connections::{ConnectionKey, ConnectionSnapshot, ConnectionStatus, ConnectionTally};
pub use conversation_messages::{
    CONVERSATION_MESSAGES_PAGE_LIMIT, ConversationMessage, ConversationMessagesResponse,
    FIRST_TURN_WORKSPACE_CONTEXT_NAME, ReplayRow,
};
pub use conversation_state::{
    ConversationStateOutcome, ConversationStatePatch, ConversationStateView,
    classify_conversation_state_response,
};
pub use ctl::{
    AddOutcome, CtlError, CtlErrorKind, CtlInstance, CtlObserved, CtlRequest, LaneReadiness,
    OP_ADD, OP_DISABLE, OP_ENABLE, OP_LIST, OP_REMOVE, OP_RESTART, OP_STATUS, RESTART_BUDGET_SECS,
    RestartOutcome, ToggleFailure, ToggleOutcome, lane_readiness, parse_add_response,
    parse_list_response, parse_restart_response, parse_status_response, parse_toggle_response,
};
pub use external_link::{
    EXTERNAL_LINK_SCHEMES, external_link_scheme, external_link_scheme_allowed,
    external_link_scheme_in,
};
pub use handoff::{
    API_BASE_HASH_KEY, BEARER_HASH_KEY, handoff_hash_fragment, is_handoff_hash_key,
    percent_encode_unreserved,
};
pub use health::health_degraded_note;
pub use markdown_inline::{InlineSpan, parse_inline_markdown};
pub use markdown_normalize::normalize_markdown_for_render;
pub use messages::{api_error_code, http_error_message, http_error_text, top_level_error_code};
pub use permission::{
    CLAMP_ORDER, DEFAULT_LEVEL, LEVELS, is_known_level, normalize_level, ordered_clamped_axes,
};
pub use permission_intent::{
    LevelWritePlan, confirms_intent, permission_level_patch, plan_level_write,
};
pub use prompt_tokens::{
    TiktokenPromptTokensSnapshot, parse_tiktoken_prompt_tokens_value, tiktoken_from_ag_ui_object,
};
pub use secrets::{
    DESKTOP_MAIN_WINDOW_LABEL, KEYRING_SERVICE, SecretSlot, WEB_API_BEARER_KEYRING_ACCOUNT,
    scoped_bearer_account,
};
pub use server_profile::{
    ServerProfile, ServerProfileDraft, ServerProfileError, build_server_profiles,
};
pub use session_ensure::{SessionEnsure, plan_session_ensure};
pub use session_model::{
    CURRENT_LAYOUT_SCHEMA_VERSION, ChatSession, DEFAULT_CHAT_SESSION_TITLE,
    LEGACY_LAYOUT_SCHEMA_VERSION, StoredMessage, StoredMessageState, TIMELINE_UI_STATE_KEY,
    V2_COMMENTARY_ROW_ID_PREFIX, V2_FINAL_ANSWER_ROW_ID, V2_THINK_ROW_ID_PREFIX,
    is_default_session_title, new_empty_session, new_session_id, prefer_or_create_empty_session,
    reclaim_disposable_blank_session, session_is_blank_chat, session_is_disposable_blank,
    session_is_unbound_empty_chat, title_from_user_prompt,
};
pub use sessions::{
    SessionListRow, conversation_id_for_resume, session_row_conversation_id_for_resume,
};
pub use setting_layer::{Effective, Layer, resolve_layer};
pub use settings_input::{
    CONTEXT_TOKENS_MAX, NumberField, TEMPERATURE_MAX, TEMPERATURE_MIN, api_base_is_valid,
    context_tokens_input, temperature_input,
};
pub use status_shell::{StatusShellProjection, project_status_shell};
pub use theme_slug::{
    DEFAULT_THEME_SLUG, THEME_CSS_SLUGS, THEME_SLUGS, THEME_SYSTEM, normalize_theme_slug,
};
pub use tool_display::{ToolDisplayInput, is_placeholder_summary, tool_display_line};
pub use url::normalize_api_base;
pub use workspace::{
    WORKSPACE_ALREADY_SET, WorkspaceDirData, WorkspaceDirEntry, WorkspaceInfo,
    WorkspaceProjectsData, WorkspaceSetError, WorkspaceSetErrorKind, WorkspaceSwitch,
    WorkspaceSwitchError, WorkspaceSwitchStep, classify_workspace_set_failure,
    parse_workspace_project_open_body, parse_workspace_set_ok_body, workspace_switch_step,
};

pub use workspace_git::{
    DETACHED_LABEL_PREFIX, DIRTY_MARKER, badge_text, dirty_marker, head_label, is_dirty, short_oid,
};
