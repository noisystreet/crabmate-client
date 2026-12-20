use futures_util::future::{Either, select};
use gloo_timers::future::TimeoutFuture;
use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

use crate::i18n::Locale;

use super::ChatStreamCallbacks;
use super::sse_frame::SseBufferProgress;
use super::sse_frame::{flush_sse_tail, process_sse_buffer_step};

/// 块边界可能截断 UTF-8：只把从开头起「完整码点」前缀解码进 `text`，余字节留在 `raw`。
fn append_chunk_to_text_buffer(raw: &mut Vec<u8>, chunk: &[u8], text: &mut String) {
    raw.extend_from_slice(chunk);
    loop {
        if raw.is_empty() {
            break;
        }
        match std::str::from_utf8(raw.as_slice()) {
            Ok(s) => {
                text.push_str(s);
                raw.clear();
                break;
            }
            Err(e) => {
                let n = e.valid_up_to();
                if n == 0 {
                    break;
                }
                text.push_str(std::str::from_utf8(&raw[..n]).expect("valid_up_to"));
                raw.drain(..n);
            }
        }
    }
}

/// 已收到 `stream_ended` 后，部分浏览器/代理可能长期不结束 body；超时则 `releaseLock` 结束挂起。
const POST_STREAM_ENDED_READ_TIMEOUT_MS: u32 = 25_000;

/// 尚未收到 `stream_ended` 时，单次 `read()` 若长期无字节（断流、掉帧、代理挂起），会永远阻塞；设上限以便回落 busy。
const PRE_STREAM_ENDED_READ_STALL_TIMEOUT_MS: u32 = 180_000;

/// 「久未等到**带 `data:` 的负载**」的回合级上限（毫秒）。
///
/// **它不是「回合结束」的判据**（#780）：服务端 axum `Sse::keep_alive(KeepAlive::default())`
/// 只发注释帧（`:\n\n`，每 15 s 一帧）。工具跑 300 s 时注释帧照发、`data:` 一帧也没有 ——
/// 旧实现把这段沉默当成「流正常结束」，于是 Loading 的工具行被盖上
/// 「已中断（流已结束仍未收到该工具的返回）」，而服务端其实把整轮跑完了。
///
/// 现在只当「还没等到终态帧」的兜底：超了按**未结束**交回上层（重连 / 报错）。
///
/// 数值是**按服务端默认值取的常量**（`max_turn_duration_seconds` 默认 3600 s），不跟
/// 服务端配置联动 —— 用户把那个上限调大时，这里仍会在 1 h 报错（报错而非假完成，可接受）。
const SSE_NO_TERMINAL_PAYLOAD_CEILING_MS: f64 = 3_600_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatStreamBodyConsumeResult {
    pub stream_finished_normally: bool,
    pub saw_stream_ended: bool,
}

enum ReadableChunkPoll {
    Chunk(wasm_bindgen::JsValue),
    /// 跳出读循环：`finished_normally` 与超时路径一致（`release_lock` 已在分支内执行）。
    /// **有没有终态帧由 `saw_stream_ended` 决定**（#780）——没有终态帧的退出不叫「完成」。
    Break {
        stream_finished_normally: bool,
    },
}

async fn poll_readable_stream_chunk(
    reader: &web_sys::ReadableStreamDefaultReader,
    saw_stream_ended: bool,
    stream_resume_job_id: Option<u64>,
) -> Result<ReadableChunkPoll, String> {
    if saw_stream_ended {
        match select(
            JsFuture::from(reader.read()),
            TimeoutFuture::new(POST_STREAM_ENDED_READ_TIMEOUT_MS),
        )
        .await
        {
            Either::Left((Ok(c), _)) => Ok(ReadableChunkPoll::Chunk(c)),
            Either::Left((Err(e), _)) => {
                if stream_resume_job_id.is_none() {
                    Err(crate::i18n::api_err_stream_read(&e))
                } else {
                    Ok(ReadableChunkPoll::Break {
                        stream_finished_normally: false,
                    })
                }
            }
            Either::Right(((), _)) => {
                reader.release_lock();
                Ok(ReadableChunkPoll::Break {
                    stream_finished_normally: true,
                })
            }
        }
    } else if stream_resume_job_id.is_none() {
        match select(
            JsFuture::from(reader.read()),
            TimeoutFuture::new(PRE_STREAM_ENDED_READ_STALL_TIMEOUT_MS),
        )
        .await
        {
            Either::Left((Ok(c), _)) => Ok(ReadableChunkPoll::Chunk(c)),
            Either::Left((Err(e), _)) => Err(crate::i18n::api_err_stream_read(&e)),
            Either::Right(((), _)) => {
                reader.release_lock();
                Ok(ReadableChunkPoll::Break {
                    // #780：读停顿 ≠ 流结束。没有终态帧就交回上层（重连 / 报错）。
                    stream_finished_normally: false,
                })
            }
        }
    } else {
        // 续流路径：不 `release_lock`（上层会重新 fetch 重连），读失败或读悬挂都交回上层重连。
        match select(
            JsFuture::from(reader.read()),
            TimeoutFuture::new(PRE_STREAM_ENDED_READ_STALL_TIMEOUT_MS),
        )
        .await
        {
            Either::Left((Ok(c), _)) => Ok(ReadableChunkPoll::Chunk(c)),
            Either::Left((Err(_), _)) | Either::Right(((), _)) => Ok(ReadableChunkPoll::Break {
                stream_finished_normally: false,
            }),
        }
    }
}

/// 让出主线程一次（宏任务），**不用 `setTimeout`**。
///
/// `TimeoutFuture::new(0)`（= `setTimeout(…, 0)`）有下限夹逼：嵌套 ≥5 层后 ≥4 ms（WebKit 上接近
/// 一帧），**页面隐藏 / 最小化时被夹到 ~1 s**。每收到一条 SSE 帧就让一次，读流吞吐就被钉在
/// 几十条/秒，而模型吐 ~49 delta/s、上游还成批（实测单批几十~上千条）→ 积压雪球：单次
/// `read()` 吞下几千条、回合从 ~80 s 拖到 ~190 s；最小化时几乎停摆（TUI 无此让步，故只有
/// desktop 慢）。`MessageChannel::postMessage` 不进定时器队列，没有下限与后台节流。
#[cfg(target_arch = "wasm32")]
async fn yield_to_main_thread() {
    use wasm_bindgen::closure::Closure;

    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let Ok(channel) = web_sys::MessageChannel::new() else {
            // 兜底：拿不到 MessageChannel 就立刻放行，至少不把 Promise 挂死。
            let _ = resolve.call0(&JsValue::UNDEFINED);
            return;
        };
        let port1 = channel.port1();
        let port2 = channel.port2();
        let value = resolve.clone();
        let cb = Closure::once_into_js(move || {
            // 消息送达后再释放 channel，避免端口被提前回收丢消息。
            drop(channel);
            let _ = value.call0(&JsValue::UNDEFINED);
        });
        port1.set_onmessage(Some(cb.unchecked_ref()));
        if port2.post_message(&JsValue::UNDEFINED).is_err() {
            // 投递失败就立刻放行，别把 Promise 挂死（否则读流会永久 await）。
            let _ = resolve.call0(&JsValue::UNDEFINED);
        }
    });
    let _ = JsFuture::from(promise).await;
}

#[cfg(not(target_arch = "wasm32"))]
async fn yield_to_main_thread() {}

/// 一次让出主线程之前，最多连续消费多少毫秒的帧（#762）。
///
/// 旧做法是「每 meaningful 帧让一次」⇒ 吞吐 ∝ 帧数：模型吐 ~49 delta/s、上游还成批
/// （实测单批几十~上千条），一次 `read()` 吞下上千帧就要让出上千次 —— 服务端早已
/// `RUN_FINISHED`，前端还在一条条读、一条条画。改成**时间片**后，让步次数 ∝ 墙钟。
const YIELD_SLICE_BUDGET_MS: f64 = 8.0;

/// 时间片用尽了吗（`elapsed_ms` = 本片已消费的毫秒数）。
///
/// 抽成纯函数只为**钉住边界**：这条判定决定「让步次数 ∝ 墙钟还是 ∝ 帧数」，一旦被改回
/// 「每帧让一次」，读流吞吐就又被成批帧钉死（#762）。`>=` 是闭区间：刚好用满也让。
#[must_use]
fn yield_budget_spent(elapsed_ms: f64) -> bool {
    elapsed_ms >= YIELD_SLICE_BUDGET_MS
}

async fn process_available_sse_frames(
    buffer: &mut String,
    last_event_id: &mut u64,
    saw_stream_ended: &mut bool,
    cbs: &ChatStreamCallbacks,
    loc: Locale,
) -> Result<SseBufferProgress, String> {
    let mut total = SseBufferProgress::default();
    let mut slice_started_ms = now_ms();
    while let Some(kind) =
        process_sse_buffer_step(buffer, last_event_id, saw_stream_ended, cbs, loc)?
    {
        let progress = SseBufferProgress {
            meaningful: usize::from(kind.counts_as_meaningful()),
            text_deltas: usize::from(kind.counts_as_text_delta()),
        };
        total.meaningful = total.meaningful.saturating_add(progress.meaningful);
        total.text_deltas = total.text_deltas.saturating_add(progress.text_deltas);
        // 按时间片让出主线程（不是按帧）：控制面（timeline 等）也会 sessions.update，
        // 别饿死它；但让步次数必须与**墙钟**成正比，否则成批到达的帧会把读流钉死。
        // 用 MessageChannel 让步而不是 `setTimeout(0)`——后者有 4 ms 下限（隐藏页 ~1 s），
        // 见 [`yield_to_main_thread`]。
        if progress.meaningful > 0 && yield_budget_spent(now_ms() - slice_started_ms) {
            yield_to_main_thread().await;
            slice_started_ms = now_ms();
        }
    }
    Ok(total)
}

/// 单调毫秒时钟（`performance.now()`）；拿不到就退回 0 —— 那会让预算永不耗尽，
/// 于是一口气消费完（host 上 `yield_to_main_thread` 本就是 no-op）。
#[cfg(target_arch = "wasm32")]
fn now_ms() -> f64 {
    web_sys::window()
        .and_then(|window| window.performance())
        .map(|perf| perf.now())
        .unwrap_or(0.0)
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> f64 {
    0.0
}

enum StreamChunkLoop {
    Continue,
    Break { stream_finished_normally: bool },
}

struct StreamChunkBuffers<'a> {
    raw: &'a mut Vec<u8>,
    buffer: &'a mut String,
    last_event_id: &'a mut u64,
    saw_stream_ended: &'a mut bool,
    last_meaningful_payload_ms: &'a mut f64,
}

async fn process_stream_chunk_value(
    chunk: &JsValue,
    bufs: &mut StreamChunkBuffers<'_>,
    cbs: &ChatStreamCallbacks,
    loc: Locale,
) -> Result<StreamChunkLoop, String> {
    let done = js_sys::Reflect::get(chunk, &JsValue::from_str("done"))
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    if done {
        // #780：读到 EOF 本身不说明「回合完成」——终态帧才说明（`finish_consume_stream_tail`
        // 会用 `saw_stream_ended` 折算）。没有终态帧的 EOF 交回上层（重连 / 报错）。
        return Ok(StreamChunkLoop::Break {
            stream_finished_normally: false,
        });
    }
    let value = js_sys::Reflect::get(chunk, &JsValue::from_str("value")).unwrap_or(JsValue::NULL);
    if let Some(u8) = value.dyn_ref::<js_sys::Uint8Array>() {
        append_chunk_to_text_buffer(bufs.raw, &u8.to_vec(), bufs.buffer);
    }
    let progress = process_available_sse_frames(
        bufs.buffer,
        bufs.last_event_id,
        bufs.saw_stream_ended,
        cbs,
        loc,
    )
    .await?;
    if progress.meaningful > 0 {
        *bufs.last_meaningful_payload_ms = js_sys::Date::now();
    }
    // 不在此处因 `stream_ended` 提前 break：提前结束 ReadableStream 消费可能导致部分环境下
    // `fetch` 身未完成、外层 `send_chat_stream` 永久 await，状态栏卡「模型生成中」。
    Ok(StreamChunkLoop::Continue)
}

/// 未收到终态帧、且已超过「久无 `data:` 负载」的回合级上限（兜底，不是完成判据）。
fn no_terminal_payload_ceiling_exceeded(
    saw_stream_ended: bool,
    now: f64,
    last_meaningful_payload_ms: f64,
) -> bool {
    !saw_stream_ended && now - last_meaningful_payload_ms > SSE_NO_TERMINAL_PAYLOAD_CEILING_MS
}

/// 消费结束收尾：补 raw 残留字节、flush 尾部 SSE，并据 `saw_stream_ended` 归一化结束标志。
fn finish_consume_stream_tail(
    raw: &mut Vec<u8>,
    buffer: &mut String,
    last_event_id: &mut u64,
    saw_stream_ended: &mut bool,
    stream_finished_normally: bool,
    cbs: &ChatStreamCallbacks,
    loc: Locale,
) -> Result<ChatStreamBodyConsumeResult, String> {
    if !raw.is_empty() {
        buffer.push_str(&String::from_utf8_lossy(raw));
        raw.clear();
    }
    let _tail_progress = flush_sse_tail(buffer, last_event_id, saw_stream_ended, cbs, loc)?;
    let finished = stream_finished_normally || *saw_stream_ended;
    Ok(ChatStreamBodyConsumeResult {
        stream_finished_normally: finished,
        saw_stream_ended: *saw_stream_ended,
    })
}

/// 消费 `/chat/stream` 响应体：UTF-8 重组、SSE 分帧与尾部 flush（与断线重连时的读失败语义一致）。
pub(super) async fn consume_chat_stream_response_body(
    rb: web_sys::ReadableStream,
    signal: &web_sys::AbortSignal,
    last_event_id: &mut u64,
    cbs: &ChatStreamCallbacks,
    loc: Locale,
    stream_resume_job_id: Option<u64>,
) -> Result<ChatStreamBodyConsumeResult, String> {
    let reader: web_sys::ReadableStreamDefaultReader = rb
        .get_reader()
        .dyn_into()
        .map_err(|_| crate::i18n::api_err_stream_reader(loc).to_string())?;

    let mut raw: Vec<u8> = Vec::new();
    let mut buffer = String::new();
    let stream_finished_normally;
    let mut saw_stream_ended = false;
    let mut last_meaningful_payload_ms = js_sys::Date::now();
    loop {
        if signal.aborted() {
            return Ok(ChatStreamBodyConsumeResult {
                stream_finished_normally: true,
                saw_stream_ended,
            });
        }
        let now = js_sys::Date::now();
        if no_terminal_payload_ceiling_exceeded(saw_stream_ended, now, last_meaningful_payload_ms) {
            reader.release_lock();
            // #780：没有终态帧就不是「完成」。交回上层：有 job id 会 `stream_resume` 续流，
            // 没有就报错 —— 两者都比「假装流已结束」诚实（后者会给工具行盖「已中断」）。
            stream_finished_normally = false;
            break;
        }
        let chunk: wasm_bindgen::JsValue =
            match poll_readable_stream_chunk(&reader, saw_stream_ended, stream_resume_job_id)
                .await?
            {
                ReadableChunkPoll::Chunk(c) => c,
                ReadableChunkPoll::Break {
                    stream_finished_normally: finished,
                } => {
                    stream_finished_normally = finished;
                    break;
                }
            };
        match process_stream_chunk_value(
            &chunk,
            &mut StreamChunkBuffers {
                raw: &mut raw,
                buffer: &mut buffer,
                last_event_id,
                saw_stream_ended: &mut saw_stream_ended,
                last_meaningful_payload_ms: &mut last_meaningful_payload_ms,
            },
            cbs,
            loc,
        )
        .await?
        {
            StreamChunkLoop::Continue => {}
            StreamChunkLoop::Break {
                stream_finished_normally: finished,
            } => {
                stream_finished_normally = finished;
                break;
            }
        }
    }
    finish_consume_stream_tail(
        &mut raw,
        &mut buffer,
        last_event_id,
        &mut saw_stream_ended,
        stream_finished_normally,
        cbs,
        loc,
    )
}

#[cfg(test)]
mod tests {
    use super::{
        SSE_NO_TERMINAL_PAYLOAD_CEILING_MS, YIELD_SLICE_BUDGET_MS, append_chunk_to_text_buffer,
        no_terminal_payload_ceiling_exceeded, yield_budget_spent,
    };

    /// #780：这条上限只在**还没收到终态帧**时生效；它触发时代表「还没结束」。
    #[test]
    fn the_no_payload_ceiling_only_fires_before_the_terminal_frame() {
        let now = 10_000_000.0;
        assert!(no_terminal_payload_ceiling_exceeded(false, now, 0.0));
        assert!(!no_terminal_payload_ceiling_exceeded(true, now, 0.0));
        // 刚收到过 data: 负载就不该触发（阈值是「多久没有」，不是「跑了多久」）
        assert!(!no_terminal_payload_ceiling_exceeded(
            false,
            now,
            now - SSE_NO_TERMINAL_PAYLOAD_CEILING_MS + 1.0
        ));
    }

    /// 上限必须**明显大于**服务端单次工具的上限（`command_timeout_secs` 默认 600 s）——
    /// 否则一个正常跑着的长工具就会被判「该重连/该报错」（旧值 180 s 就是这么踩的，见 #780）。
    #[test]
    fn the_ceiling_sits_above_the_server_tool_timeout() {
        let ceiling = SSE_NO_TERMINAL_PAYLOAD_CEILING_MS;
        assert!(
            ceiling > 600_000.0,
            "上限须大于 command_timeout_secs（默认 600 s）"
        );
    }

    /// 刚开一片就让出 = 退回「每帧让一次」（旧 bug）：预算内不得让步。
    #[test]
    fn a_fresh_slice_never_yields() {
        assert!(!yield_budget_spent(0.0));
        assert!(!yield_budget_spent(YIELD_SLICE_BUDGET_MS / 2.0));
    }

    /// 边界闭区间：用满即让；超过更得让。
    #[test]
    fn the_budget_boundary_is_spent() {
        assert!(yield_budget_spent(YIELD_SLICE_BUDGET_MS));
        assert!(yield_budget_spent(YIELD_SLICE_BUDGET_MS + 1.0));
    }

    /// 预算必须落在**一帧之内**（60 fps ≈ 16.7 ms）：比一帧还大就等于让读流独占帧预算，
    /// 布局 / 绘制要掉帧。
    #[test]
    fn the_budget_stays_inside_one_frame() {
        // 先绑成局部量：直接对常量 `assert!` 会被 clippy 判成 `assertions_on_constants`。
        let budget = YIELD_SLICE_BUDGET_MS;
        assert!(budget > 0.0, "预算须为正");
        assert!(budget < 16.0, "预算须小于一帧（约 16.7 ms）");
    }

    /// 完整 ASCII 块：直接追加到 text，raw 清空。
    #[test]
    fn append_ascii_chunk() {
        let mut raw = Vec::new();
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, b"hello", &mut text);
        assert_eq!(text, "hello");
        assert!(raw.is_empty());
    }

    /// 多字节 UTF-8 完整块（中文）。
    #[test]
    fn append_utf8_chunk() {
        let mut raw = Vec::new();
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, "你好世界".as_bytes(), &mut text);
        assert_eq!(text, "你好世界");
        assert!(raw.is_empty());
    }

    /// 块边界截断 UTF-8：3 字节中文字符只给了前 2 字节，应留在 raw 中。
    #[test]
    fn append_truncated_utf8_keeps_in_raw() {
        let mut raw = Vec::new();
        let mut text = String::new();
        // "你" = [0xE4, 0xBD, 0xA0]，只给前 2 字节
        append_chunk_to_text_buffer(&mut raw, &[0xE4, 0xBD], &mut text);
        assert!(text.is_empty());
        assert_eq!(raw, vec![0xE4, 0xBD]);
    }

    /// 前一个块留下不完整字节，后一个块补全。
    #[test]
    fn append_completes_partial_from_previous_chunk() {
        let mut raw = vec![0xE4, 0xBD]; // "你" 的前 2 字节
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, &[0xA0], &mut text); // "你" 的最后一字节
        assert_eq!(text, "你");
        assert!(raw.is_empty());
    }

    /// 前一个块留下不完整字节，后一个块仍不完整：应继续留在 raw。
    #[test]
    fn append_partial_then_still_partial() {
        let mut raw = vec![0xE4]; // 某 3 字节字符的第 1 字节
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, &[0xBD], &mut text); // 第 2 字节，仍不完整
        assert!(text.is_empty());
        assert_eq!(raw, vec![0xE4, 0xBD]);
    }

    /// 空 chunk：不应改变任何状态。
    #[test]
    fn append_empty_chunk_noop() {
        let mut raw = Vec::new();
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, b"", &mut text);
        assert!(text.is_empty());
        assert!(raw.is_empty());
    }

    /// 混合：前一段完整 ASCII + 后一段不完整 UTF-8 前缀。
    #[test]
    fn append_ascii_then_truncated_utf8() {
        let mut raw = Vec::new();
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, b"abc", &mut text);
        assert_eq!(text, "abc");
        assert!(raw.is_empty());

        append_chunk_to_text_buffer(&mut raw, &[0xE4, 0xBD], &mut text);
        assert_eq!(text, "abc");
        assert_eq!(raw, vec![0xE4, 0xBD]);
    }

    /// raw 中已有不完整字节，追加新 chunk 后仍不完整。
    #[test]
    fn append_to_non_empty_raw() {
        let mut raw = vec![0xE4, 0xBD]; // 不完整
        let mut text = String::new();
        // 追加完整 ASCII
        append_chunk_to_text_buffer(&mut raw, b"!", &mut text);
        // raw 仍不完整（0xE4 0xBD 0x21 不是合法 UTF-8 前缀序列）
        assert!(text.is_empty());
        assert_eq!(raw, vec![0xE4, 0xBD, 0x21]);
    }

    /// 连续追加多个完整块。
    #[test]
    fn append_multiple_full_chunks() {
        let mut raw = Vec::new();
        let mut text = String::new();
        append_chunk_to_text_buffer(&mut raw, b"ab", &mut text);
        append_chunk_to_text_buffer(&mut raw, b"cd", &mut text);
        assert_eq!(text, "abcd");
        assert!(raw.is_empty());
    }
}
