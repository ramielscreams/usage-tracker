# NVIDIA

Since version 1.2.0 the widget asks NVIDIA's servers directly, with your API key. It needs no other AI application, reads no other program's records and works the same whichever of them is installed. Checked with a personal key on 29 December 2026.

## Short answer

**NVIDIA publishes how much you may use, but reports nowhere how much you have used.** The widget therefore shows the limits and an empty ring with "—". A percentage would be an invention.

| | Available | Source |
|---|---|---|
| Limits: requests per day and per minute | Yes, "up to", the same for everyone | NVIDIA's console |
| Key accepted, kind of key, access to hosted models, membership | Yes | NVIDIA account service |
| Hosted models, and whether they are running | Yes | NVIDIA's model list and Cloud Functions |
| Wait time, if NVIDIA asks the widget itself to wait | Yes | The answer's `Retry-After` |
| Requests made, succeeded, failed, rate-limited | **No** | |
| Tokens of any kind | **No** | |
| Remaining allowance, reset time, credits | **No** | |
| Use per model, last used model, last request | **No** | |
| Use on other devices or in other applications | **No** | |

NVIDIA's words for the limits are "Up to 40 rpm" and "10,000 requests per day", and "Rate limits may vary by model and traffic from other users may cause throttling". The widget reads these texts each time and takes the numbers from them. None is built in.

## Requests

At start, every 15 minutes, on *Refresh*, and after the network or the PC comes back:

| Request | Key sent | Used for |
|---|---|---|
| `POST api.ngc.nvidia.com/v3/keys/get-caller-info` | Yes | Whether the key is accepted, its kind and services |
| `GET api.ngc.nvidia.com/v2/users/me/developer-programs` | Yes | Developer Program membership |
| `GET api.nvcf.nvidia.com/v2/nvcf/functions?visibility=public` | Yes | State of the functions behind the models |
| `GET build.nvidia.com/api/runtime/content/copy.yaml` | No | The limits the console shows as "Your API Rate Limits" |
| `GET integrate.api.nvidia.com/v1/models` | No | The hosted models. With a key the list is the same |

None of them runs a model or uses any allowance. The last-but-one is not a documented interface; it is what NVIDIA's own page loads. If it changes, the old limits stay, marked "As of", and no number is made up.

A failed read is repeated after 30 seconds, then after ever longer pauses of up to 30 minutes. If NVIDIA asks for a pause, not even *Refresh* overrides it. Figures from before a failure stay and are marked.

## Where usage was looked for

With a personal key whose account owns its organisation (role `ORG_OWNER`):

| Place | Result |
|---|---|
| **NGC activity log**, `POST /v3/orgs/{org}/audit-logs` | Works, but holds **no model requests**. 2,066 entries from seven hours were all account operations: roles, memberships, keys, services. Two model requests made in that time are missing. The same is true of tokens and model names |
| Cloud Functions metrics, `/v2/orgs/{org}/nvcf/metrics/functions/…` | 403, access denied. Meant for owners of a function |
| NGC metering | 404. NVIDIA's client offers it only for registry storage and GPU use |
| Credits, usage, quota and limits in NGC | 404 under every path tried |
| List of the account's keys | 403 with an API key |
| Usage paths known from other providers, on `integrate.api.nvidia.com` | 404 |
| Limit headers of `integrate.api.nvidia.com` | None on the requests that run no model. The `x-ratelimit` headers of `api.ngc.nvidia.com` are about that service, not about models |
| Function descriptions, field `rateLimit` | Not present in any of 126 |
| Code of build.nvidia.com | Shows the limits above and a list of keys. No usage figure was found in the parts that load without signing in |

Two notes for anyone who tries the activity log. The [reference](https://docs.api.nvidia.com/ngc/reference/createlogquery) names the parameters `startTime` and `endTime`; the service ignores these silently and returns nothing. NVIDIA's own [client](https://pypi.org/project/ngcsdk/) sends `start`, `end` and `sort`. A query for three days took three and a half minutes and 13 MB, so it would not suit a widget even if it held usage.

The pages behind the sign-in of org.ngc.nvidia.com were not inspected.

## Your key

The widget uses the key saved in *Integration settings > NVIDIA API key*, which is kept in Windows Credential Manager. Without one it uses your `NVIDIA_API_KEY` variable, if you have it, and notices when you change it.

- It goes to `api.ngc.nvidia.com` and `api.nvcf.nvidia.com` only, encrypted, never on a command line and never along a redirect.
- It is not in the settings file, Diagnostics or any log. The settings keep a short hash of the account ID, to notice another account.
- Removing the program deletes the saved key. The variable is yours and stays.

A personal key needs no special permission for this, beyond the *Public API Endpoints* service it needs for the models anyway.

## Models

*NVIDIA models* in the menu lists what NVIDIA hosts: 33 models on 29 December 2026. You can search, filter by developer, family and type, and mark favourites.

- **State.** "Active", "Degraded" and "Inactive" are NVIDIA's words for the function behind the model. The two are matched by name, which worked for 17 of 33 that day; the others say "Listed". If one of several versions is active, the model is.
- **It is not a promise.** An active model can still be closed to your account. An inactive one explains a 404 "not found for account".
- **Type** comes from the model's name, except where NVIDIA states it. The context size is shown where NVIDIA publishes it, which it does for few models.

## If NVIDIA starts to report usage

Then `nvidia.rs` fills in a `Limit` as the other two adapters do. Ring, percentage, countdown, colours and notifications follow without further work, because NVIDIA already uses the same components.
