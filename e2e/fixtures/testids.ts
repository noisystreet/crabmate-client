/**
 * `data-testid` 的**单一来源**（issue #776 P1「选择器常量表」）。
 *
 * 为什么：`getByTestId("status-bar")` 与 `'[data-testid="status-bar"]'` 这种字面量曾散在
 * 43 个 spec / 3 个 fixture 里（199 + 163 处、76 个名字）—— 前端改一个 testid 就得满仓
 * grep 字符串。这里按 `camelCase(testid)` 建表：
 *
 * ```ts
 * page.getByTestId(TESTID.statusBar)                        // getByTestId 形态
 * page.locator(`[data-testid="${TESTID.statusBar}"] .x`)   // CSS 形态
 * ```
 *
 * 门禁 `scripts/check-e2e-testid-literal.sh` 盯着：`e2e/**`（本文件除外）不许再写这两种字面量。
 *
 * **优先 `getByRole`**：能按 role + 可访问名定位的（按钮 / 对话框 / 输入框）先用 `getByRole`
 * —— 它测的是用户与读屏器看到的东西；`testid` 只在没有稳定 role 可用时才用。
 * 表里没有的 testid 就加到这一处，别在 spec 里写字面量。
 */
export const TESTID = {
  approvalAllowAlways: "approval-allow-always",
  approvalAllowOnce: "approval-allow-once",
  approvalDeny: "approval-deny",
  approvalModal: "approval-modal",
  changelistFiles: "changelist-files",
  changelistFilesAdded: "changelist-files-added",
  changelistFilesDeleted: "changelist-files-deleted",
  changelistFilesModified: "changelist-files-modified",
  chatBodyEditor: "chat-body-editor",
  chatColumn: "chat-column",
  chatComposerInput: "chat-composer-input",
  chatLoadOlder: "chat-load-older",
  chatMessagesScroller: "chat-messages-scroller",
  chatSendButton: "chat-send-button",
  chatStopButton: "chat-stop-button",
  chatTuiStreamView: "chat-tui-stream-view",
  chatTuiToolProcess: "chat-tui-tool-process",
  chatTuiTranscript: "chat-tui-transcript",
  chatTuiTrimCard: "chat-tui-trim-card",
  chatTuiTurnActions: "chat-tui-turn-actions",
  composerClarificationInput: "composer-clarification-input",
  composerClarificationPanel: "composer-clarification-panel",
  composerClarificationSubmit: "composer-clarification-submit",
  ctxLaneDisconnect: "ctx-lane-disconnect",
  errorToast: "error-toast",
  githubEmbedPage: "github-embed-page",
  helpPanelBody: "help-panel-body",
  hydrationParseError: "hydration-parse-error",
  hydrationRetry: "hydration-retry",
  ideEditorBody: "ide-editor-body",
  ideLayoutRoot: "ide-layout-root",
  ideTab0: "ide-tab-0",
  messageTurnCtxBranch: "message-turn-ctx-branch",
  messageTurnCtxCopy: "message-turn-ctx-copy",
  messageTurnCtxMenu: "message-turn-ctx-menu",
  messageTurnCtxRegen: "message-turn-ctx-regen",
  messageTurnCtxRetry: "message-turn-ctx-retry",
  navNewChat: "nav-new-chat",
  navRailBackdrop: "nav-rail-backdrop",
  navRailCtlConnect: "nav-rail-ctl-connect",
  navRailLaneRow: "nav-rail-lane-row",
  navSessionStreaming: "nav-session-streaming",
  navToggleSearch: "nav-toggle-search",
  sessionCtxDelete: "session-ctx-delete",
  sessionListModal: "session-list-modal",
  settingsBack: "settings-back",
  settingsMcpBlock: "settings-mcp-block",
  settingsMcpImportApply: "settings-mcp-import-apply",
  settingsMcpImportJson: "settings-mcp-import-json",
  settingsMcpSave: "settings-mcp-save",
  settingsModelsAdd: "settings-models-add",
  settingsModelsAddSubmit: "settings-models-add-submit",
  settingsModelsNewBase: "settings-models-new-base",
  settingsModelsNewKey: "settings-models-new-key",
  settingsModelsNewLabel: "settings-models-new-label",
  settingsModelsNewModel: "settings-models-new-model",
  settingsNavLlm: "settings-nav-llm",
  settingsNavMcp: "settings-nav-mcp",
  settingsOpen: "settings-open",
  settingsPage: "settings-page",
  settingsShowTurnContextInject: "settings-show-turn-context-inject",
  shellConfirmCancel: "shell-confirm-cancel",
  shellConfirmDialog: "shell-confirm-dialog",
  shellConfirmOk: "shell-confirm-ok",
  sideColumnBackdrop: "side-column-backdrop",
  sidePanel: "side-panel",
  chatMenuFile: "chat-menu-file",
  shellMenuResetWorkspace: "shell-menu-reset-workspace",
  sideShellToolbar: "side-shell-toolbar",
  sideToolbarGithubRepo: "side-toolbar-github-repo",
  sideViewTrigger: "side-view-trigger",
  statusAgentRoleTrigger: "status-agent-role-trigger",
  statusBar: "status-bar",
  statusFetchRetry: "status-fetch-retry",
  statusThinkingToggle: "status-thinking-toggle",
  statusViewChip: "status-view-chip",
  workspaceGitBadge: "workspace-git-badge",
  workspacePanel: "workspace-panel",
  workspaceRootTitle: "workspace-root-title",
} as const;
