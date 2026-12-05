//! `tui-connections.toml` 的读取（issue #353 的 W3）。
//!
//! **为什么另开一个文件**（而不是并进 `tui-panes.json` / `tui-drafts.json`）：那两份落在
//! `XDG_STATE_HOME`，语义是「上次看成的样子」，坏了回默认即可；连接清单是用户手写维护的
//! **配置**，走 `XDG_CONFIG_HOME`，读不懂时必须明确报错 —— 否则一次手误就会让整批 lane
//! 静默消失，用户只会看到「怎么少连了几台」。
//!
//! 纯校验（绝对 URL / 归一化 / 重名）在 `crabmate_client_api::server_profile`；本模块只
//! 负责路径、TOML、错误上下文，以及「密钥不许进文件」的拒绝。IO 只在这里，client-api
//! 保持纯净。
//!
//! 接线（把 profile 变成启动 lane、逐条 `/health` 探测）在 #353 的后续 PR；本 PR 先落
//! 加载层与用例，因此暂时允许未使用，接线后删掉下面这行。
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use crabmate_client_api::{ServerProfile, ServerProfileDraft, build_server_profiles};
use serde::Deserialize;

/// 覆盖落盘路径的环境变量（排查、或多套配置各存一份时用）；空串按未设置处理。
pub(crate) const PATH_ENV: &str = "CM_TUI_CONNECTIONS";

/// `XDG_CONFIG_HOME` / `~/.config` 下的相对路径。
fn relative_path() -> PathBuf {
    Path::new("crabmate").join("tui-connections.toml")
}

/// TOML 顶层结构：每段 `[[server]]` 一条 profile。
///
/// `#[serde(default)]`：文件存在但还没写条目（或只有注释）时视同空清单，而不是「读不懂」。
/// `deny_unknown_fields` 兜住拼写错误：`[[servers]]` 或字段名拼错若被静默忽略，
/// 用户会以为配置生效了，接线后则表现为整批 lane 静默消失 / 模型钉点失效。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFile {
    #[serde(default)]
    server: Vec<ServerProfileDraft>,
}

/// 落盘路径：`CM_TUI_CONNECTIONS` ＞ `$XDG_CONFIG_HOME` ＞ `$HOME/.config`。
///
/// 三个值都当参数传进来（而不是在函数里读环境变量），单测才能直接喂值 —— 测试里改进程
/// 环境与并行用例共享，属于数据竞争。三者都拿不到时返回 `None`：容器里既无 HOME 也无
/// XDG 时，猜一个路径去读只会读到一个不存在的地方。
pub(crate) fn resolve_path(
    override_: Option<&OsStr>,
    config_home: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(path) = override_.filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let base = config_home
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join(relative_path()))
}

/// 本进程的落盘路径（按 [`resolve_path`] 的优先级读环境变量）。
pub(crate) fn store_path() -> Option<PathBuf> {
    resolve_path(
        std::env::var_os(PATH_ENV).as_deref(),
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// 读取本进程的连接清单。
///
/// 没有可用的路径（无 HOME / XDG）视同「没有配置文件」，返回空清单：这不该阻止启动。
pub(crate) fn load() -> Result<Vec<ServerProfile>> {
    let Some(path) = store_path() else {
        return Ok(Vec::new());
    };
    load_from(&path)
}

/// 读取指定文件；文件不存在返回空清单，其余 IO / 解析错误带路径上下文上抛。
pub(crate) fn load_from(path: &Path) -> Result<Vec<ServerProfile>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err(e).with_context(|| format!("读取连接清单 {} 失败", path.display()));
        }
    };
    parse(&text).with_context(|| format!("解析连接清单 {} 失败", path.display()))
}

/// 解析 TOML 文本（不含 IO，便于用例直接喂字符串）。
fn parse(text: &str) -> Result<Vec<ServerProfile>> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    // 先按通用 TOML 解析一遍：`StoredFile` 会忽略未知字段，而 `bearer` 必须在被忽略前拦下。
    let value: toml::Value = toml::from_str(text).context("不是合法的 TOML")?;
    reject_bearer(&value)?;
    let file: StoredFile = toml::from_str(text).context("结构不匹配（每段连接需要 [[server]]）")?;
    build_server_profiles(file.server).map_err(anyhow::Error::from)
}

/// 拒绝把密钥写进配置文件。
///
/// 不静默忽略：用户写了 `bearer = "..."` 就是相信它生效了；实际它既不会被读取，还已经
/// 明文躺在磁盘上。宁可启动失败，也要把「密钥只走 `--bearer` / env / 钥匙串」说清楚。
///
/// 递归扫描整份 TOML，而不只看 `[[server]]` 条目：写在根表或别的表里的 bearer 同样是
/// 「用户以为生效、实际被忽略」的密钥落盘。
fn reject_bearer(value: &toml::Value) -> Result<()> {
    match value {
        toml::Value::Table(table) => {
            if table.contains_key("bearer") {
                bail!(
                    "连接清单出现 `bearer`：密钥只走 `--bearer` / \
                     `CM_WEB_API_BEARER_TOKEN` / 本机钥匙串，禁止写入该文件"
                );
            }
            for child in table.values() {
                reject_bearer(child)?;
            }
        }
        toml::Value::Array(items) => {
            for item in items {
                reject_bearer(item)?;
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[[server]]
name = "proj-a"
api_base = "http://127.0.0.1:8081/"
model = "deepseek-chat"
llm_api_base = "https://api.deepseek.com/v1"

[[server]]
api_base = "http://127.0.0.1:8082"
"#;

    #[test]
    fn parses_profiles_in_order_and_normalizes() {
        let profiles = parse(SAMPLE).expect("合法配置");
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].name, "proj-a");
        assert_eq!(profiles[0].api_base, "http://127.0.0.1:8081");
        assert_eq!(profiles[0].model.as_deref(), Some("deepseek-chat"));
        // 第二条没写 name：回落成 api_base（与 `--connect name=url` 一致）。
        assert_eq!(profiles[1].name, "http://127.0.0.1:8082");
    }

    #[test]
    fn empty_file_is_an_empty_list() {
        assert!(
            parse("  \n# 还没写条目\n")
                .expect("空文件不是错误")
                .is_empty()
        );
    }

    #[test]
    fn rejects_a_bearer_key_with_a_reason() {
        let text = r#"
[[server]]
name = "proj-a"
api_base = "http://127.0.0.1:8081"
bearer = "secret"
"#;
        let err = format!("{:#}", parse(text).expect_err("bearer 必须拒绝"));
        assert!(err.contains("bearer"), "{err}");
        assert!(
            err.contains("钥匙串") || err.contains("CM_WEB_API_BEARER_TOKEN"),
            "{err}"
        );
    }

    #[test]
    fn rejects_a_bearer_key_outside_the_server_entries() {
        let text = r#"
bearer = "secret"

[[server]]
name = "proj-a"
api_base = "http://127.0.0.1:8081"
"#;
        let err = format!("{:#}", parse(text).expect_err("根级 bearer 也必须拒绝"));
        assert!(err.contains("bearer"), "{err}");
    }

    #[test]
    fn rejects_unknown_section_and_field_names() {
        let section = "[[servers]]\nname = \"a\"\napi_base = \"http://h:1\"\n";
        let err = format!("{:#}", parse(section).expect_err("[[servers]] 拼错应报错"));
        assert!(err.contains("server") || err.contains("unknown"), "{err}");

        let field = "[[server]]\nname = \"a\"\napi_base = \"http://h:1\"\nunknown_key = \"x\"\n";
        let err = format!("{:#}", parse(field).expect_err("未知字段应报错"));
        assert!(
            err.contains("unknown_key") || err.contains("unknown"),
            "{err}"
        );
    }

    #[test]
    fn reports_invalid_api_base() {
        let text = r#"
[[server]]
name = "proj-a"
api_base = "127.0.0.1:8081"
"#;
        let err = format!("{:#}", parse(text).expect_err("相对地址应拒绝"));
        assert!(err.contains("invalid api_base"), "{err}");
    }

    #[test]
    fn malformed_toml_is_an_error() {
        let err = format!(
            "{:#}",
            parse("[[server]\nname = 1").expect_err("语法错应报错")
        );
        assert!(err.contains("TOML"), "{err}");
    }

    #[test]
    fn missing_file_is_an_empty_list() {
        let path = std::env::temp_dir().join(format!(
            "cm-tui-connections-missing-{}.toml",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        assert!(load_from(&path).expect("文件不存在应回落空清单").is_empty());
    }

    #[test]
    fn reads_profiles_from_disk() {
        let dir =
            std::env::temp_dir().join(format!("cm-tui-connections-ok-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("tui-connections.toml");
        fs::write(&path, SAMPLE).expect("写临时配置");
        let profiles = load_from(&path).expect("读取成功");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(profiles.len(), 2);
    }

    #[test]
    fn resolve_path_prefers_override_then_xdg_then_home() {
        let override_ = OsStr::new("/tmp/custom.toml");
        let xdg = OsStr::new("/xdg");
        let home = OsStr::new("/home/u");
        assert_eq!(
            resolve_path(Some(override_), Some(xdg), Some(home)),
            Some(PathBuf::from("/tmp/custom.toml"))
        );
        assert_eq!(
            resolve_path(None, Some(xdg), Some(home)),
            Some(PathBuf::from("/xdg/crabmate/tui-connections.toml"))
        );
        assert_eq!(
            resolve_path(None, None, Some(home)),
            Some(PathBuf::from(
                "/home/u/.config/crabmate/tui-connections.toml"
            ))
        );
        // 空串按未设置处理。
        assert_eq!(
            resolve_path(Some(OsStr::new("")), Some(xdg), None),
            Some(PathBuf::from("/xdg/crabmate/tui-connections.toml"))
        );
        assert_eq!(resolve_path(None, None, None), None);
    }
}
