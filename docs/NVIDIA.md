# NVIDIA through OpenCode

Added in version 1.1.0, checked on 29 December 2026 with OpenCode Desktop 2.6.7.

## What is known, and what is not

NVIDIA publishes no way to read your rate limit, remaining credits or usage, and its documentation gives no fixed number: answers on its developer forum say limits [vary by model](https://forums.developer.nvidia.com/t/request-more-4-000-credits-option-on-build-nvidia-com/344567) and [depend on use and traffic](https://forums.developer.nvidia.com/t/api-rate-limit-increase-is-not-granted-by-requesting-it-here/368420). Nothing official says whether requests are counted per account, key or endpoint. So the widget shows **counts, never a percentage**, and says "Not reported by NVIDIA" where a limit would be. Your own limit is in the account menu on build.nvidia.com.

| Metric | Shown | Source |
|---|---|---|
| Requests, successes, failures | Today, 7 and 30 days, per model | OpenCode's records on this PC |
| Input, output, reasoning and cached tokens | Same | Same |
| Active model, sessions working, requests running | Yes | Same |
| Context used | Percent, where the window size is published | Same, with OpenCode's model catalogue |
| Requests and tokens in the last minute, today's busiest minute | Observed, not a limit | Same |
| Rate-limit events | Count, including those a retry got past | Same (status 429) |
| Time until the next try | Only when NVIDIA sent one | `retryAfterMs`, or OpenCode's planned retry |
| Cost | As OpenCode recorded it | Same |
| Rate limit, remaining allowance, credits, reset times | **Not available** | No source exists |
| Use outside OpenCode with the same key | **Not available** | No source exists |

In the ring, NVIDIA has 24 dots instead of a gauge: the hours of today, lit when requests were made.

## Accounting

- **By who runs the model.** Qwen on NVIDIA's API counts as NVIDIA. NVIDIA's free models on OpenCode's own service are listed separately and never added in, because they do not use your key. Models on other providers are ignored.
- **`session_message` is authoritative.** The older `message` table is read too, for versions before 1.18. Rows that were moved keep their id and count once.
- **Started, then completed.** OpenCode writes a row when a request starts and fills in the tokens at the end. Each read therefore goes back to the oldest unfinished request, and at least 10 minutes.
- **Forked sessions** repeat their parent's rows under new ids. They are recognised by content and counted once.
- **Retries** within one request count as one request. Every "too many requests" answer on the way counts as a rate-limit event.
- **Compactions** are requests and count. Requests you stopped count neither as success nor as failure.
- **Background calls** such as session titles are missing: OpenCode adds them to the session's total without saying which model did them. On the test PC they were about 1% of the uncached input.

## Reading OpenCode's database

Read-only, with the SQLite that is part of Windows, opened for a few milliseconds at a time. Only model names, counts, times and status codes are selected. Messages, titles, error texts and the credential tables are never read, and no key is used.

- While OpenCode runs, its write-ahead log is respected, so a read never blocks a write. Without a log nobody has the database open, and it is read without creating any file.
- Windows reports changes to the open log late. Its length and time are checked every 0.8 seconds for 30 minutes after the last change, then every 10 seconds. If OpenCode is closed, nothing is checked.
- A locked database is tried again after 2 seconds; the figures stay. An unknown layout shows "Unreadable", not zero.

## The model list

Two sources are combined, once a day and with *Refresh*:

1. NVIDIA's public list, `GET https://integrate.api.nvidia.com/v1/models`, fetched with Windows' own `curl.exe`. No key is sent. With a key, the answer was the same.
2. OpenCode's cached catalogue, `~/.cache/opencode/models.json`, for names, sizes and types.

On 29 December 2026 that made **39 models from 14 developers**:

| | |
|---|---|
| In NVIDIA's list | 33 |
| In both | 17 |
| Only in NVIDIA's list | 16, mostly embeddings, classifiers and older models |
| Only in OpenCode's catalogue | 6: image, speech and video models that use other endpoints |
| Same model, two ids | `nvidia/ai-synthetic-video-detector` and `nvidia/synthetic-video-detector` |

Types: 16 text, 14 reasoning, 9 vision, 8 embeddings, 6 video, 5 classification, 3 image, 3 audio, 2 safety, 1 coding, 1 translation (a model can have several). For models only in NVIDIA's list the type usually comes from the name.

New models appear by themselves and are marked "New" for a week. A model missing from the list is marked "Withdrawn" and keeps its history. A model that neither list knows counts as soon as it is used. A failed or empty answer changes nothing.

**Listed does not mean available to you.** NVIDIA's list is the same for everyone. "Answered" means a request succeeded in the last 30 days; "Not available" means NVIDIA answered 404 or 410 to the last one. "No recent use" is just that: the widget sends no test requests.

## Limitations

- Status 429 and 402 were tested with invented records; none occurred on the test PC.
- Embeddings, images and speech are listed, but OpenCode records only chat requests, so there is no usage to show for them.
- Figures cover this PC and the last 30 days.
