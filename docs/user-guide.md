[ English | [简体中文](user-guide.zh-CN.md) ]

# User Guide

## Scope

BBDown Rust currently exposes a reusable `bbdown-core` package / `bbdown_core` crate and a CLI for
deterministic metadata, download-plan resolution, media download execution, sidecar downloads, and
append-only danmaku sidecar updates, plus optional ffmpeg muxing. Supported input families include
normal videos, PGC and intl episodes, PUGV/cheese courses, B23 short links, favorite lists, space
videos, collections, series, homepage recommendations, per-video related recommendations, watch
history, watch-later lists, following feeds, and space dynamic feeds.

## Release Archives

GitHub releases provide prepackaged `bbdown` CLI archives for Linux x86_64, macOS x86_64,
macOS aarch64, and Windows x86_64. Download the archive for your platform, verify it against the
adjacent `.sha256` file if needed, extract it, and place the `bbdown` or `bbdown.exe` binary on your
`PATH`. Archives also include English and Simplified Chinese README files, user guides, embedding
guides, architecture guides, and `LICENSE`. After installing the binary, run `bbdown --version` to
confirm the archive version.

## Crate Publishing

The crates.io publish target is the reusable `bbdown-core` library package. Use
`just publish-dry-run` for a local locked dry run that tolerates an uncommitted worktree, and use
`just publish-dry-run-strict` or `cargo publish --dry-run -p bbdown-core --locked` to reproduce the
clean CI gate. The `bbdown-cli` package is marked `publish = false`; install or distribute the CLI
through GitHub release archives instead. Version `0.9.0` adds typed CDN
transfer diagnostics and WBI-signed personal-space dynamic feed requests, including continuation pages.
Version `0.10.0` introduces per-video related recommendations, a bounded metadata-page
API for following and space-dynamic feeds, and authenticated SpaceDynamic initialization when device
cookie values are missing. It also records a reproducible CDN performance baseline; in both added
sample invocations, sequential download was faster than either Range control for that fixture. The
`0.10.0` line does not implement automatic CDN routing or adaptive policy. Use the `0.10.0` CLI for
its related-recommendation input and `bbdown-core = "0.10"` for its new library APIs; `0.9.0` does
not include them. If a matching `0.10.0` binary or crate package is not available, use the matching
source checkout or a local path dependency.
The `0.11.0` source release adds ordinary-video search and selected-row PGC recognition, domestic
PGC episode groups, timetable and movie/TV index metadata, popular-video metadata, and global ranking
metadata. Ranking no longer has an arbitrary 100-row cap and defaults to a 1 MiB cap per response.
These features do not add channels, topics, automatic CDN routing, persistent CDN health, or adaptive
CDN policy. See the [v0.11.0 release notes](release-notes/v0.11.0.md) and
[official releases](https://github.com/Joey-Project/BBDown-rust/releases) for archive availability.
The `0.8.0` release added preserving danmaku refresh and credential-account identity APIs to the earlier
`0.7.0` networking and downloader features. The published networking controls focus on opt-in CDN
selection, probing and parallel transfer, bundled network catalogs, and independent PGC Web playurl routing. These controls require explicit selection; the
catalogs are snapshots, and listed endpoints are checked only when a user runs a probe or selects a
route. Embedding callers should still prefer
constructors such as `DownloadOptions::new`, `StreamSelection::new`, and
`Default` over public struct literals, and treat public plan output containers as consumed data
surfaces that may gain fields while the crate matures.

## Library Embedding

Use the `bbdown_core` crate from the `bbdown-core` package when another Rust project needs typed
metadata, download plans, download execution reports, or restricted-area resolver diagnostics
without spawning the CLI. The repository embedding guide has copyable examples for `ClientConfig`,
`EndpointConfig`, credentials, restricted-area proxies, and `DownloadOptions`: `docs/embedding.md`.

Embedding callers should keep configuration construction on `Default`, `new`, and `with_*` methods.
The CLI in this workspace follows the same path, so these builders are covered by normal CI and mock
e2e tests.

## Metadata

Use `info` to resolve metadata:

```bash
bbdown info av170001 --json
bbdown info BV1qt4y1X7TW --json
bbdown info ep267851 --json
bbdown info ss26801 --select latest --json
bbdown info md22718131 --select episode:267851 --json
bbdown info https://b23.tv/example --json
bbdown info cheese/ep101 --json
bbdown info cheese/ss202 --select latest --json
bbdown info fav456 --json
bbdown info mid123 --select 1,3-5 --json
bbdown info collection456 --json
bbdown info series456 --select latest --json
bbdown info recommendations --select latest --json
bbdown info related:av170001 --select latest --json
bbdown info history --select latest --json
bbdown info watch-later --select latest --json
bbdown info following --select latest --json
bbdown info https://www.bilibili.com/medialist/detail/ml1103407912 --json
bbdown info https://www.bilibili.com/list/ml1103407912 --json
bbdown info 'https://www.bilibili.com/list/1958703906?sid=547718' --json
bbdown info 'https://space.bilibili.com/123/favlist?fid=456' --json
bbdown info 'https://space.bilibili.com/123/dynamic' --select latest --json
bbdown info 'https://space.bilibili.com/123/lists/456?type=series' --json
bbdown info https://www.bilibili.com/account/history --select latest --json
```

Season, media, and `cheese/ss...` inputs require `--select` in non-interactive mode. Supported
selectors are `latest`, `all`, `episode:<epid>`, numeric index selectors, and `page:<index>`.
`current` is only meaningful for `ep`, `cheese/ep`, and `bilibili.tv` episode URLs, where the input
already identifies the current episode.

Numeric index selectors apply to video pages, PGC/PUGV episode indexes, and batch collection item
indexes. Use `--select 2`, `--select page:2`, `--select 1,3-5`, or `--select page:2-4,7`. Lists and
ranges preserve the requested order and deduplicate repeated indexes. `episode:<epid>` still selects
an exact PGC episode id rather than an episode index.

Domestic PGC season metadata also reports `episode_groups` in `info` output. Each group has a
`kind` (`main` or `section`), optional upstream `source_id` and `title`, and
`episode_positions`. Positions are zero-based indexes into the complete `SeasonMetadata.episodes`
list; they are not episode IDs or the one-based indexes shown to users. Group order, section titles,
empty sections, and duplicate titles follow the upstream season response. The main group's title
and ID come from the upstream `positive` object when provided; missing values stay `null`.
`info --json` includes the full groups even when `--select` chooses only some
episodes; human-readable `info` shows group headings and each member's global episode index and
title. `latest` continues to select the last main episode; download planning uses the selected
episodes, including supplementary episodes when requested. All existing flat selectors retain
their meaning. Intl and PUGV seasons keep their flat behavior.
In the resolved JSON envelope, groups are at `season.season.episode_groups`, while selected
episodes are at `season.selected_episodes`.

PGC season and review metadata requests use the configured PGC base at `/pgc/view/web/season` and
`/pgc/review/user`. To select a trusted local or private metadata gateway in the CLI, set
`--pgc-base http://127.0.0.1:8080` (or `BBDOWN_PGC_BASE`). The service must implement the exact
routes and compatible response payloads used by the requests. The existing `PgcWebPlayurlRoute`
controls only Web playurl requests; it does not route metadata. No public gateway or automatic
metadata fallback is provided.

Favorite lists, space videos, collections, series, homepage recommendations, watch history,
watch-later lists, following feeds, and space dynamic feeds are batch inputs. Use `--select latest` for the first
parsed item in the upstream list order. JSON metadata keeps the full parsed collection item list
under `collection.collection.items` and reports the active subset under `collection.selected_items`;
empty collections are valid empty lists.

Favorite list URLs are accepted from shorthand ids, space favlist pages, canonical
`/list/ml...` pages, and `/medialist/.../ml...` pages. Space collection and series URLs retain the
owner mid from `/space.bilibili.com/<mid>/...` or `/list/<mid>?sid=...` so the resolver can use the
newer owner-scoped space APIs.
Recommendation input accepts `recommendations`, `recommendation`, `recommend`, and the Bilibili
homepage URL. It fetches homepage recommendation batches and currently emits normal-video `av`
cards; non-video recommendation cards are skipped, and explicit index selection may walk additional
`fresh_idx` refresh batches within a safety cap to cover the filtered video cards.
Per-video related recommendations accept `related:<video>`, where `<video>` is a numeric aid,
`av`/`BV` id, or official desktop/mobile Bilibili video URL, including
`https://m.bilibili.com/video/...`. This resolves one finite batch from
`/x/web-interface/archive/related`; it does not paginate, recursively fetch related videos, or fetch
the source video's metadata. Results preserve upstream order, exclude the source, invalid records,
and OGV records, and deduplicate by aid. `--select` indexes the resulting list; without a selector or
with `--select all`, info returns the full batch, while plan/download process all selected entries.
`latest` means the first returned related video. Homepage aliases and the homepage URL keep their
existing homepage-feed meaning. The endpoint uses the ordinary web API request path and may accept
the configured cookie; anonymous upstream requests may be restricted. Related recommendations were
introduced in `0.10.0`; version `0.9.0` does not include this input. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.
Watch-history input accepts `history` and `https://www.bilibili.com/account/history`. It requires an
authenticated web cookie and currently emits normal-video `archive` records; other history business
types such as PGC, live, or article records are skipped until those item shapes have dedicated
collection planning support.
Watch-later input accepts `watchlater`, `watch-later`, `watch_later`, `later`, `toview`,
`https://www.bilibili.com/watchlater`, and `https://www.bilibili.com/list/watchlater`. It requires
an authenticated web cookie and emits normal videos from the authenticated account's watch-later
list.
Following feed input accepts `following`, `https://t.bilibili.com/`, and
`https://www.bilibili.com/account/dynamic`. It requires an authenticated web cookie and currently
emits normal-video archive cards from the authenticated account's following feed. Space dynamic feed
input accepts `https://space.bilibili.com/<mid>/dynamic`, can run anonymously, and currently emits
public normal-video archive cards; non-video dynamic cards are skipped. Requests, including paginated
continuations, are signed with WBI.
For authenticated SpaceDynamic requests, version `0.10.0` obtains server-issued
device-cookie values when a new feed request needs `buvid3` or `buvid4` and the configured cookie has
no non-empty value for that name. It uses a temporary request header and a clone-shared in-memory
cache; configured credentials are not changed. Following feeds do not use this initializer.

## Ordinary Video Search

Ordinary video search is available in the `v0.11.0` source release. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.

Use `search` to fetch one bounded page of ordinary video keyword results as metadata:

```bash
bbdown search "Rust async" --json
bbdown search "Rust async" --page 2 --order pubdate --json
```

The keyword must be 1 to 200 UTF-8 bytes after trimming and must not contain control characters;
invalid keywords are rejected, not silently shortened. Before WBI signing and sending, search
normalization removes ASCII `!`, `'`, `(`, `)`, and `*`, then trims surrounding whitespace again;
a keyword that becomes empty is rejected.

`--page` defaults to `1` and accepts any positive page number. `--order` defaults to `totalrank`; supported
values are `totalrank`, `click` (play count), `pubdate`, `dm` (danmaku count), `stow` (favorites), and
`scores` (comments). Each upstream page is fetched as a whole, with at most 20 raw rows; there is no
local page-size option that could skip upstream rows.
Output includes the service-reported positive page (or the requested page when the response omits
that field), page size, reported total and total page count, and `next_page` when the API reports a
continuation. `next_page` is derived from the actual page. Pass another explicit `--page` to request
another page.

To resolve search results through the existing video path, use `search:<keyword>` or an official
Bilibili video-search URL with its `keyword`, `page`, and `order` query parameters. For example:

```bash
bbdown info 'search:Rust async' --select 1,3-4 --json
bbdown plan 'search:Rust async' --select 2 --json
bbdown playback 'search:Rust async' --select 2 --json
bbdown download 'search:Rust async' --select 2 --output-dir downloads
```

These generic commands require an explicit numeric selection, range, or `all`. Indexes are
one-based within the page fetched by that command; `all` means all results from that one bounded
page. Each use of `search:<keyword>` or a search URL runs a fresh query, so the upstream order may
change and `--select N` does not pin an item from a page shown earlier. Use the displayed item's
BVID or aid as an ordinary video input to target that exact result. Only selected
rows are hydrated through the ordinary video resolver for metadata, planning, playback, or download. The
standalone `search` command does not hydrate video details, resolve streams, or download media. A
credential store or named credential profile is not required or loaded by this anonymous command. A
selected ordinary UGC result uses the first video part (P1), following collection-item planning behavior.
To choose another part, take the selected result's BVID or aid and pass it to the ordinary video
input with its usual `--select` page index.

Using a displayed BVID or aid directly keeps the existing direct-video behavior. Automatic PGC
episode recognition applies only when a result is selected through search input. After that path
confirms a PGC episode, use the `epid` shown in its plan as `ep<ID>` for later commands that must keep
the exact episode; direct BVID/aid input does not inherit the search selection's PGC context.

Search results remain an ordinary-video listing and keep the existing collection JSON shape; the
search item itself does not gain a PGC episode field. When the selected BVID or aid's official
`view` response has a `data.redirect_url` on `bilibili.com` or `www.bilibili.com` matching
`/bangumi/play/ep<ID>`, the resolver reads `/pgc/view/web/season?ep_id=<ID>` through `--pgc-base` /
`BBDOWN_PGC_BASE`. It accepts the match only when the returned season contains that episode and its
aid matches the selected video. Planning, playback, and download preserve the confirmed episode ID
and cid. If an episode redirect cannot be confirmed, resolution fails explicitly; it does not guess
a PGC identity or treat an ordinary error as a regional restriction. Confirmed PGC episodes use
the configured PGC Web playurl route; Web and APP retain their existing restricted-area proxy
fallback. TV playurl semantics do not change.

Search metadata uses `--api-base` / `BBDOWN_API_BASE` for `/x/web-interface/nav` and
`/x/web-interface/wbi/search/type`. A caller may point it at a trusted compatible service that
implements both endpoints and their response shapes;
the existing `--pgc-base` is used for PGC metadata, while `PgcWebPlayurlRoute` only controls PGC Web
playurl. Search
requests are anonymous and never receive configured credentials or cookies. After explicit result
selection, hydration returns to the ordinary video resolver and follows its existing credential
profile rules. The search endpoint makes at most two API requests per page, caps each JSON response
at 1 MiB, and uses the configured request timeout. A compatible endpoint or successful request
does not guarantee regional availability.
The anonymous live probe recorded for this feature confirms metadata search only; it does not
establish real `view` or playurl access, playback planning, or download availability.

## Popular Video Metadata

The `popular` command is available in the `v0.11.0` source release. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.

Fetch one page of popular-video metadata:

```bash
bbdown popular --json
bbdown popular --page 2 --page-size 10 --json
```

Page defaults to 1 and page size defaults to 20; page size must be 1–20. Each invocation makes one
anonymous GET through `--api-base` / `BBDOWN_API_BASE` to
`/x/web-interface/popular?pn=<page>&ps=<page-size>`. The response is limited to 1 MiB and uses the
configured request timeout. Redirects are not followed. This command uses only `api_base` and the
request timeout; it does not inspect credential profiles or run credential preflight, renewal,
resolver, restricted-area, or PGC configuration. It does not load or send configured credentials,
cookies, or access keys. A compatible configured endpoint must support this route and its response
shape.

JSON reports `requested_page`, `requested_page_size`, `has_next`, `next_page`, and `items`. The
upstream response supplies `data.list` and `data.no_more`, but does not echo the page or a total;
page fields in the result describe the request. `no_more` determines whether `next_page` is present.
The popular list can change between requests, so this API does not promise a fixed snapshot, stable
ordering, or a total count. It does not follow pages automatically.

Items expose a positive `aid`, optional `bvid`, `title`, optional `author`, duration, and optional
display metadata and counters. When a BVID is present, its decoded aid must agree with the row's aid;
a conflicting pair rejects the response. A missing BVID remains absent. This is metadata only: the command does not hydrate video details,
resolve playurl, or request image or media content. It does not add a generic input or selected-row
PGC detection. To target a displayed result, explicitly pass its BVID or aid to an existing command,
which then follows the ordinary direct-video behavior and its existing access rules. The global
ranking is available separately through `bbdown ranking`.

## Global Ranking Metadata

The `ranking` command is available in the `v0.11.0` source release. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.

Fetch the current global ranking:

```bash
bbdown ranking
bbdown ranking --json
bbdown ranking --max-response-bytes 2097152 --json
```

Each invocation uses `--api-base` / `BBDOWN_API_BASE` and may first make at most one anonymous GET to
`/x/web-interface/nav` for public `wbi_img` keys. Navigation codes `0` and `-101` are accepted for
key extraction. It then makes one WBI-signed GET to
`/x/web-interface/ranking/v2?rid=0&type=all&web_location=333.934`; the signer adds `wts` and `w_rid`.
The ranking category and type are fixed. Each request uses the configured per-request timeout, does
not follow redirects, and has a 1 MiB response cap by default. `--max-response-bytes` changes the
one byte-cap value applied separately to each response; each response gets that full cap, and they do not share a combined byte budget. The value must be positive; zero is rejected before
any HTTP request. No navigation-key cache is introduced. All valid ranking rows are returned in
source order, with no arbitrary row-count limit.

Only `api_base`, the request timeout, and the response-size option are used. This command does not inspect credential profiles,
run credential preflight or renewal, initialize device cookies, or use account credentials, cookies,
ticket endpoints, resolver, restricted-area, or PGC paths. A configured endpoint must support both the
navigation and ranking routes, the query parameters, and the response shapes, including forwarding
the signed ranking query.
API errors are returned through the normal command error path; a compatible endpoint does not
guarantee that a request will succeed.

The JSON result contains an optional `note` and `items`. Each item has a one-based `rank` derived
from its position in the response, plus `aid`, optional `bvid`, and `title`. Optional fields are
`author`, `author_mid`, `duration_seconds`, `pub_time`, `cover_url`, `description`, `category_name`,
and `stats`. A missing, null, empty, or whitespace-only BVID remains absent. `stats` contains
optional view, danmaku, reply, favorite, coin, share, and like counters.
The list is dynamic: it has no fixed time period, requests do not share a fixed snapshot, and the API
does not promise a total or stable ordering. There is no pagination or configurable category/type in
this slice.

This is metadata only. The command does not hydrate details, resolve playurl, or request images or
media. It does not add a generic input or selected-row PGC detection. To target an item, explicitly
pass its BVID or aid to an existing command; it follows ordinary direct-video behavior and existing
access rules.

## Category Video Batch

The `v0.11.1` source release adds a metadata-only command:

```bash
bbdown category list --rid 1 --json
bbdown category list --rid 13 --batch-size 15 --max-response-bytes 2097152 --json
```

The command makes one anonymous request to `/x/web-interface/newlist?rid=<rid>&pn=1&ps=<batch-size>`
through the configured API base. The default batch size is 20 and the default decoded response cap
is 1 MiB; `--max-response-bytes` can raise or lower the byte cap. There is no arbitrary row-count
limit. All three query values (`rid`, batch size, and byte cap) must be positive; no additional
numeric upper bounds are imposed. It uses the request timeout and API base only, does not follow
redirects, and does not initialize credential or PGC resolver state. A configured API base must
support this path, query, and response envelope.

The command preserves every row in a valid archive batch in source order within the response cap;
malformed required fields fail the batch instead of silently dropping rows. The requested batch
size is not a guarantee that the service returns that many rows. The endpoint's tested `page.count`
may be zero while `archives` is nonempty, and tested `pn=2` did not advance the sample rows, so this
API fixes `pn=1` and exposes no total or continuation fields. It makes no stable-order or latest-item
guarantee. `category_id`/`category_name` map to each row’s `tid`/`tname`, and
`category_v2_id`/`category_v2_name` map to `tidv2`/`tnamev2`; the pairs independently describe the
row and are not inferred to match the requested RID or each other. The command
does not add generic inputs, item selection, hydration, playurl resolution, or downloads. The opt-in live configuration command is documented below; a complete or current-effective category taxonomy, pagination, dynamic channel feeds, and topic pages remain future work.

## Category Catalog Snapshot

The `v0.11.1` source release provides an offline catalog command:

```bash
bbdown category catalog --json
```

The command reads bundled JSON and does not use a client, network, credentials, resolver, or request timeout. The free Rust function `bbdown_core::category_catalog() -> bbdown_core::Result<CategoryCatalog>` provides the same data offline. Each catalog entry has `name`, `url`, optional `channel_id`, optional `sub_channel_id`, optional `tid`, and recursive `children` fields. Navigation IDs are independent: `channel_id` and `sub_channel_id` are not translations of `tid`.

The data is the frontend's bundled `channelList` fallback snapshot, not a live or complete taxonomy. The frontend may replace it from a remote key-value menu at runtime; this command does not fetch that override or the separate `sideChannelList`. The snapshot includes 28 root and 114 nested entries in source order, including 12 entries without a `tid`, repeated `tid` values 17 and 138, `tid=246` on two distinct car subentries, and mixed UGC, PGC, and non-video destinations. It has no UGC/PGC discriminator, so the shape does not establish that every `tid` is usable with `category list` or that every route lists videos. A known selected `tid`, such as `1` for the animation entry in this snapshot, can be explicitly passed to `bbdown category list --rid 1`; no automatic ID conversion or listing is performed.

The snapshot reports `scope=bundled_channel_menu_fallback`, `captured_at=2026-10-22T22:32:44.646206Z`, `source_url=https://www.bilibili.com/c/douga/`, `source_asset_url=https://s1.hdslb.com/bfs/static/shanks/channel/assets/index-bedd2c00.js`, and `source_asset_sha256=e9a6380a51acb054d8728db716a10a13818371a7834ba5f4f53a4b7872cfcbcb`. `captured_at` records when the asset was fetched, not an upstream revision. URLs are normalized to HTTPS and tracking-only `visit_id` parameters are removed; menu paths, functional query parameters, and functional URL fragments are preserved. The CLI's human output groups child entries under their parent and keeps navigation IDs separate from `tid`; JSON includes the provenance and all entry fields.

This is a navigational snapshot, not ID translation, generic URL parsing, content enumeration, or a video listing. Use `category list` only with an explicitly chosen RID. The opt-in live command below reads remote configuration, but a full current-effective or visible menu, complete taxonomy, automatic route classification, dynamic channel feeds, and topic pages remain future work.

## Live Channel Menu Configuration

`bbdown category catalog --live [--max-response-bytes N] [--json]` is an opt-in request in the current source checkout. Without `--live`, `bbdown category catalog [--json]` remains the offline bundled fallback described above and makes no request.

Live mode uses the configured API base and positive request timeout to make one anonymous GET to `/x/kv-frontend/namespace/data?appKey=333.1339&nscode=10` without following redirects. It sends the configured anonymous `User-Agent`, `Accept: application/json`, and fixed `Referer: https://www.bilibili.com/`, never a Cookie or access key. It does not load credentials, PGC metadata, resolver, or restricted-area proxy settings.

The default positive `--max-response-bytes` limit is 1 MiB and applies both to decoded HTTP response bytes and to the cumulative encoded bytes of selected records plus the UTF-8 bytes of each materialized root key; duplicate key occurrences are charged repeatedly before materialization. There is no arbitrary row-count cap or literal heap-byte guarantee. Users may raise this same cap for larger configuration. Missing or malformed required source fields, including sort or referenced records, are explicit errors; the command does not silently fall back to the offline snapshot.

The result is `scope=remote_channel_menu_config`, optional opaque `version_id` and `app_version_id`, and ordered `entries`. Each recursive entry has optional root `key`, `name`, `url`, `route`, optional `channel_id`, `sub_channel_id`, `tid`, `season_type`, `enable_sub`, and `children`. Root KV keys are not route or category IDs; child entries have no root key. Explicit zero TIDs and duplicate entries are preserved. An empty URL remains empty, and a protocol-relative URL is normalized to HTTPS. Numeric `enable_sub` is retained as supplied; all configured children are included even when the value is zero. No UGC/PGC type or RID mapping is inferred.

This is remote configuration metadata, not a claim about the website's effective or visible menu: runtime selection, unsorted entries, side-menu groups, and the entries omitted from the source ordering are outside this API. It does not enumerate content, create feeds or pages, hydrate items, request playurl or media, or provide an automatic conversion from menu IDs to `category list --rid`. Empty configured arrays are a successful menu with zero entries. For wire fields and API usage, see the embedding guide.

## PGC Timetable

The timetable command is available in the `v0.11.0` source release. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.

Fetch the upstream timetable for anime (the default) or Chinese animation:

```bash
bbdown timetable --json
bbdown timetable --type anime --json
bbdown timetable --type guochuang --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type anime --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type guochuang --json
```

By default, the command makes one anonymous request through the configured PGC metadata base
(`--pgc-base` / `BBDOWN_PGC_BASE`) to `/pgc/web/timeline/v2`, with only `season_type=1` for anime or
`season_type=4` for Chinese animation. To use a caller-selected service, supply the global service
base and capabilities before the command, and declare the separate `timetable` capability as shown
above. The service must support this endpoint and response shape; `season` or `media-review` alone
does not enable timetable routing. Service-only routing does not fall back to `--pgc-base`, the
official API, or a proxy. The request does not send configured credentials or cookies and does not
follow redirects. The decoded response limit is the smaller of the service limit (8 MiB by default,
or the configured service limit) and the timetable's 1 MiB limit. This capability is separate from
`PgcWebPlayurlRoute`, which covers PGC Web playurl only.

JSON returns the selected `kind`, the upstream `latest` block, and ordered `days`. Each day retains
its source `date`, `date_ts`, `day_of_week`, `is_today`, and episode list, including empty days. Each
episode carries its optional positive `episode_id`, `season_id`, title, `pub_index`, `pub_time`,
`pub_ts`, `published` state, `delayed` state, optional `delay_index`, optional `delay_reason`, and
optional `cover_url`. `latest` is preserved as the service's separate block; its name does
not define any additional freshness or selection semantics. `date` and `pub_time` are service labels;
the client does not convert them to the local timezone. The response is one server-defined window:
the command has no date range, pagination, or local window option.

When a row has an `episode_id`, its exact `ep<ID>` can be passed to the existing `info`, `plan`,
`playback`, or `download` commands. A missing episode ID is not synthesized; the row retains its
`ss<ID>` season ID, which still requires an explicit episode selection through the existing season
workflow. Timetable output is metadata only. A `published: false` row is not a promise that it can
be played or downloaded, and even a published episode remains subject to the existing account and
regional access rules. Movie and TV category-index metadata is available through the separate
`pgc-index` command described below.

## PGC Movie and TV Index

The `pgc-index` command is available in the `v0.11.0` source release. Check [official releases](https://github.com/Joey-Project/BBDown-rust/releases) for CLI archive availability.

List one page of movie results (the default type) or TV series, or inspect that category's filters:

```bash
bbdown pgc-index list --type movie --page 1 --page-size 20 --order play --json
bbdown pgc-index list --type tv --order follow --ascending --area '<keyword from filters output>' --json
bbdown pgc-index filters --type movie --json
```

The source checkout can route both index endpoints through a caller-selected metadata service by
declaring the independent `index` capability. Put the global service flags before the command:

```bash
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index filters --type movie --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index list --type tv --page 1 --page-size 2 --order play --json
```

Without this pair, the existing configured `--pgc-base` route is unchanged. Service-only routing
requires `index` for both `/pgc/season/index/result` and `/pgc/season/index/condition` and for either
category; it makes anonymous requests, does not follow redirects, and never falls back to the
configured PGC base or proxy. It preserves the existing query parameters and parsed filter/order
values. The decoded response limit is the smaller of the index's existing 1 MiB cap and the service
limit (8 MiB by default, or its configured value).

The list command returns one metadata page. Its defaults are movie, page 1, 20 rows, and descending
play order. Page size can be 1–20. Movie supports `play`, `updated`, `release-date`, and `score`;
TV supports `play`, `updated`, `danmaku`, `follow`, and `score`. Score supports descending order
only. `--ascending` selects ascending order for other supported sorts. Filter arguments accept the
opaque `keyword` values returned by the corresponding `filters` command (`--style` maps to the
upstream `style_id` field); filter names, IDs, and release-date intervals can differ by category and
are passed through without cross-category interpretation.

Each command makes one anonymous request through `--pgc-base` / `BBDOWN_PGC_BASE` to its matching
PGC metadata endpoint. Listing does not fetch filter conditions automatically, paginate, hydrate
season metadata, or resolve streams. Both endpoints must be supported by a configured compatible
service; `PgcWebPlayurlRoute` only selects PGC Web playurl routing. Requests do not load credential
profiles or send configured credentials or cookies, do not follow redirects, use the configured
request timeout, and cap each JSON response at 1 MiB. Filter values must be non-empty, contain no
control characters, and fit within 256 UTF-8 bytes. The filters response is bounded to 32 filter
groups, 4096 aggregate values, and 64 order choices. List output includes the actual service page
and page size, total count, and a `next_page` hint when another page is available.

Rows expose the positive `season_id`, optional `media_id` and `first_episode_id`, title, and optional
subtitle, cover, `index_show`, finished state, score, display order, and season status. The episode
ID is the upstream first episode, not the newest episode. Missing IDs remain absent; a listing row
does not promise that its season or episodes can be accessed. Use an explicit `ss<ID>` or `md<ID>`
with the existing season workflow and select an episode; `latest` retains its existing meaning of
the last main episode. An available exact episode ID can be passed as `ep<ID>` under the existing
access rules. This metadata command does not add generic inputs, automatic page hydration, or
download behavior. Other PGC categories and popular/ranking lists are separate work.

## Download Plans

Use `plan` to resolve stream, subtitle, and danmaku availability:

```bash
bbdown plan av170001 --json
bbdown plan ep267851 --json
bbdown plan ss26801 --select latest --json
bbdown plan https://www.bilibili.tv/en/play/34613/341736 --json
bbdown plan cheese/ep101 --json
bbdown plan fav456 --select 1,3-5 --json
bbdown plan recommendations --select latest --json
bbdown plan related:BV1xx411c7mD --select 1 --json
bbdown plan history --select latest --json
bbdown plan watch-later --select latest --json
bbdown plan following --select latest --json
bbdown plan 'https://space.bilibili.com/123/channel/collectiondetail?sid=456' --select all --json
```

The JSON output contains:

- `entries`: selected pages, episodes, or batch collection items.
- `streams.qualities`: currently selectable DASH video quality ids with optional descriptions from
  the playurl response.
- `streams.accept_quality`: raw accepted video quality ids retained for compatibility.
- `streams.videos`: DASH video tracks.
- `streams.audios`: DASH audio tracks, including available Dolby or FLAC audio and any upstream
  `language` / `language_doc` metadata.
- `streams.flv_segments`: legacy FLV segments when the playurl response uses `durl`.
- `cover_url`: optional cover image URL used by download cover sidecars.
- `subtitles`: discovered subtitle tracks, including `is_ai_generated`, `ai_type`, and `ai_status`
  metadata when the upstream response exposes AI-generated subtitles.
- `chapters`: optional chapter metadata discovered from the selected player metadata endpoint.
- `danmaku.xml_url`: the XML comment endpoint for the entry `cid`.

Planning is side-effect free. It does not create files, download media, or call ffmpeg.
For batch inputs, planning fetches and emits only the selected entries because collection metadata
belongs to `info`.
Human-readable plan output lists the same selectable quality ids and stream summaries, so users can
choose download quality without parsing JSON by hand.
PGC and intl planning may still require eligible account or region access. When intl metadata
returns a region-limit payload, the CLI reports it as an access restriction.
When configured, PGC playurl resolution falls back to restricted-area proxy candidates and includes
resolver diagnostics in the entry JSON.

## Playback Request Specs

Use `playback` when another service needs selected media request specs for streaming or caching:

```bash
bbdown playback av170001 --json
bbdown --playurl-mode tv playback av170001 --json
bbdown --playurl-mode app playback av170001 --json
bbdown playback ss26801 --select latest --json
bbdown playback fav456 --select 1,3-5 --json
```

The command resolves the same selected entries as `plan`, then emits `PlaybackPlan` JSON. Each
variant contains DASH video/audio request specs or FLV segment specs with primary URL, backup URLs,
headers, mime type, codec, bandwidth, dimensions, duration, size, cache-key metadata, and
AVPlayer-oriented selection hints with exact codec strings when known, codec families, and a
`format_key`.
Playback entries also include codec/mime-compatible ABR groups, and each DASH variant points back
to its group and low-to-high level index so a downstream cache/player service can switch compatible
levels without losing already cached media objects. This is a read-only planning surface: it does
not download media, start a player, create HLS playlists, serve segments, or register completed
artifacts. Downstream cache/player services own those runtime concerns.
Use `--playurl-mode tv` or `BBDOWN_PLAYURL_MODE=tv` when a downstream integration needs media
request specs from BBDown-compatible TV HTTP playurl endpoints. TV mode applies to normal videos and
PGC episodes, uses the TV-specific access key saved by `auth login-tv`, and can be pointed at a mock
or proxy with `--tv-api-base` / `BBDOWN_TV_API_BASE`.
Use `--playurl-mode app` or `BBDOWN_PLAYURL_MODE=app` when a downstream integration needs media
request specs from BBDown-compatible APP gRPC playurl endpoints. APP mode applies to normal videos
and PGC episodes. It uses a Bilibili main/BALH generic access key before the saved TV access key;
when the selected profile marks the generic key as `bili_intl_oauth2`, or when the profile has no
provider metadata because it came from a legacy flat credential file, APP mode prefers the TV key
and only falls back to that generic key when no TV key is available. It can be pointed at mocks or proxies
with `--app-grpc-base` / `BBDOWN_APP_GRPC_BASE` and `--app-pgc-grpc-base` /
`BBDOWN_APP_PGC_GRPC_BASE`; the normal-video APP default uses `https://grpc.biliapi.net`, and the
PGC APP default uses the same gRPC host. PGC APP gRPC
restricted or preview-only signals still fall back to
configured restricted-area HTTP playurl proxies when reported by region-limit messages, APP
permission-denied gRPC status, or PGC response-body metadata. Proxy fallback URLs use only the
generic imported access key and never the TV-specific token. The resolver checks non-zero gRPC status
in both initial headers and trailing metadata. APP DASH resolution and frame-rate metadata is
preserved in playback JSON. If an APP response returns multiple legacy FLV segment qualities, only
the highest-quality segment set is exposed so the downloader and playback JSON never mix segments
from different qualities.

## Downloads

Use `download` to resolve a plan and write files:

```bash
bbdown download av170001 --output-dir downloads
bbdown download ss26801 --select latest --output-dir downloads
bbdown download fav456 --select 1,3-5 --output-dir downloads
bbdown download av170001 --output-dir downloads --no-mux --json
bbdown download av170001 --video-quality 64 --audio-quality 30216 --output-dir downloads
bbdown download av170001 --audio-language ja-JP --output-dir downloads
bbdown download av170001 --only subtitle --output-dir downloads --json
bbdown download av170001 --output-dir downloads --archive-file downloads/archive.json --on-duplicate keep-both
bbdown download av170001 --output-template "{title}-{entry_count:02}" --entry-template "{index:02}-{entry_title}" --mux-template "{index:02}-{entry_title}"
bbdown danmaku update av170001 --archive-file downloads/archive.json --danmaku-format xml,ass --json
bbdown download av170001 --upos-host upos-sz-mirrorcoso1.bilivideo.com --no-mux
bbdown download av170001 --output-dir downloads --no-mux --json --progress-json
```

The command downloads the first complete DASH video/audio pair for each entry by default. Use
`bbdown plan` first to inspect available ids, then pass `--video-quality <ID>` or
`--audio-quality <ID>` to select a specific DASH video or audio stream. Pass
`--audio-language <LANG>` to choose the first DASH audio stream whose `language` or `language_doc`
matches the requested value case-insensitively; it can be combined with `--audio-quality` when the
upstream exposes multiple language tracks with repeated ids. Requested ids or languages must exist
in the plan for that entry; otherwise the command reports the available ids or languages and fails
before writing media. Explicit stream selection is included in archive content keys so different
chosen qualities or audio languages do not overwrite one another's archive records. When DASH media
is incomplete and legacy FLV `durl` segments are available, it downloads those segments instead.
Explicit stream selection requires DASH media and therefore disables FLV fallback for that entry. If
neither shape is complete, the download fails before writing media.
Pass `--progress-json` to emit `DownloadProgressEvent` JSON Lines on stderr while keeping the
normal human output or `--json` report on stdout. Events cover plan start/completion, entry
start/completion/failure, file start/chunk/completion/failure, transfer-byte and transfer-diagnostic
events, mux start/completion/failure, and plan completion/failure/cancellation, so wrappers can
stream progress without scraping the final report. Each JSON object uses a snake_case `type` tag such as `file_progress`, `file_failed`, or
`plan_cancelled`; paths are serialized as strings. On failure, stderr can contain both JSON Lines
and the final CLI error line, so wrappers should parse only JSON object lines. Pressing `Ctrl-C`
requests a graceful cancellation: the command exits non-zero, emits `plan_cancelled` when
`--progress-json` is active, removes newly created partial files, rolls resumed files back to the
pre-attempt size, and leaves already completed entries in place. Press `Ctrl-C` again to force an
immediate process exit. When the CLI is waiting at the interactive archive duplicate prompt,
`Ctrl-C` exits immediately with status 130; pass `--on-duplicate` for non-interactive wrappers.

The published `0.9.0` release emits `transfer_bytes_received` and `transfer_diagnostic` events.
The first reports each HTTP response-body chunk delivered to and consumed by the application after
status/header checks and before body-length validation or file writing; an unconsumed rejected body counts as zero. Counts
follow the client's transparent content-decoding configuration, so they are not compressed entity
bytes or all wire traffic. Sum `bytes_delta` for consumed body bytes, and treat `bytes_received` as a
request-local cumulative value rather than another delta. These values are not bytes written. A
whole-file HTTP error response such as 404 or 500 that is rejected before body consumption is
reported with `invalid_response` and zero `bytes_received`.
Byte-event `request_id` values are scoped to one file-transfer operation. Diagnostic events have
optional request ID and phase fields because some outcomes are operation-level.
`transfer_diagnostic` reports typed candidate selections/exclusions, scheduled retries, whole-file
fallbacks, and request outcomes without raw URLs or upstream error text. This covers file responses
(including media and sidecars) and CDN probes/ranges, not metadata, playurl, or authentication API
requests. Selection means only that a candidate passed compatibility preflight; it does not prove
full-representation identity. Phases identify automatic probes, shard probes, range chunks,
whole-file requests, or standalone probes. Cancellation can leave a
request without a terminal diagnostic while preserving byte events already emitted. These events
are included in the published `0.9.0` crate.
Shard candidate selections and exclusions are emitted after all candidate probes complete as
operation-level diagnostics with `request_id: null` and phase `shard_probe`; they do not reuse
request IDs whose probe completion events have already been emitted. This phase remains
`shard_probe` when no compatible group is available and the transfer falls back. Host labels
contain only a parsed host and optional port, without URL paths, queries, or credentials. Probe
timeouts use `timed_out`; span/probe failures use `probe_failed`, while `size_mismatch` is reserved
for an explicit total-size mismatch. Byte deltas still count chunks actually consumed. For resumed
body-length outcomes, `incomplete_body`/`oversized_body` classification uses the declared
`Content-Range` span when present, or the remaining expected file length otherwise. This diagnostic
classification does not relax response-length validation or resume rollback.
Scheme-only candidate differences use `scheme_mismatch`; `path_query_mismatch` is reserved for an
actual path or query difference. These reasons describe the existing same-scheme compatibility
policy and do not change which candidates are compatible. For whole-file requests, a successful
`request_finished` diagnostic is emitted before `file_completed`, after the response body has been
consumed and flushed, its length has been validated, and any required file replacement has
succeeded. A resume already complete when the server responds with HTTP 416 uses the same completion
path, avoiding a duplicate success diagnostic. A file operation that ends in failure or
cancellation does not emit `file_completed`; cancellation or dropping may still leave a request
without a terminal diagnostic.

Example `--progress-json` lines:

```json
{"type":"file_progress","entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","bytes_delta":1048576,"bytes_written":1048576,"resumed_from":0,"expected_size":5242880}
{"type":"file_failed","entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","attempt":1,"max_attempts":3,"error":"HTTP error: ..."}
{"type":"transfer_bytes_received","request_id":1,"entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","phase":"whole_file","host":"cdn.example:8443","bytes_delta":65536,"bytes_received":65536}
{"type":"transfer_diagnostic","request_id":1,"entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","phase":"whole_file","host":"cdn.example:8443","diagnostic":{"event":"request_finished","outcome":{"status":"succeeded"},"bytes_received":65536}}
{"type":"plan_failed","title":"Mock video","output_dir":"downloads/Mock video","completed_entries":0,"error":"HTTP error: ..."}
{"type":"plan_cancelled","title":"Mock video","output_dir":"downloads/Mock video","completed_entries":0,"error":"download cancelled by Ctrl-C"}
```
Cover, subtitle, and danmaku sidecars are enabled by default when the plan has those URLs. Disable
them individually with `--no-cover`, `--no-subtitles`, and `--no-danmaku`.
Danmaku sidecars default to XML. Use `--danmaku-format ass` to generate only `danmaku.ass`, or
`--danmaku-format xml,ass` to keep both `danmaku.xml` and `danmaku.ass`.
Use `--subtitle-ai include|prefer-non-ai|exclude-ai|only-ai` to keep all AI-generated subtitles,
drop AI-generated subtitles when a non-AI track for the same language exists, exclude AI-generated
subtitles entirely, or download only AI-generated subtitles. Non-default subtitle AI policies are
included in archive keys so different subtitle sidecar sets do not satisfy one another's duplicate
preflight.
For example, `bbdown download BV1LwyLzAE9x --only subtitle --subtitle-ai only-ai` downloads only
AI subtitle tracks. Sign-in may be needed for Bilibili to return those tracks. Extensionless AI
subtitle JSON responses from Bilibili are saved with a `.json` extension.

Use `--only video`, `--only audio`, `--only subtitle`, `--only danmaku`, or `--only cover` to write
one output kind for each planned entry. `video` and `audio` modes select DASH streams and accept the
matching quality flag; `subtitle`, `danmaku`, and `cover` modes do not require media streams and
reject media quality flags. Single-output modes skip muxing even when `--no-mux` is omitted.
When `--archive-file` is used, single-output records are tracked separately from full downloads, so
a cover-only or audio-only run does not mark the complete media download as already done.
ASS-only and multi-format danmaku outputs are also tracked separately from XML-only danmaku output.

Use `--output-template`, `--entry-template`, and `--mux-template` to customize the output root
directory name, per-entry directory name, and muxed file stem. Templates render one filesystem
component and are sanitized after placeholder expansion; they are not subdirectory paths. Output
templates can use `{title}` and `{entry_count}`. Entry and mux templates can use `{title}`,
`{entry_title}` or `{page_title}`, `{index}` or `{page}`, `{aid}`, `{bvid}`, `{cid}`, `{epid}`, and
`{content_id}`. Numeric placeholders accept zero padding such as `{index:03}` or
`{entry_count:02}`. Use `{{` and `}}` for literal braces. Media, cover, subtitle, and danmaku
sidecar filenames remain stable so resume targets, duplicate subtitle tracks, and archive records
stay predictable. Entry templates must render a unique directory name for every selected entry; use
`{index}` or `{content_id}` when page titles may repeat.

The CLI applies media-host policy only to DASH and FLV media candidates. It leaves cover, subtitle,
and danmaku sidecar URLs unchanged. By default, the CLI treats non-local media URLs with explicit
ports, `pcdn`/`mcdn` host names, or Akamai hosts as PCDN-like candidates and rewrites those
candidates to the built-in BBDown fallback host. Localhost and private-network hosts are preserved
so mock servers and private proxies keep working. Use `--allow-pcdn` to keep original PCDN-like
media candidates, `--upos-host <HOST>` to rewrite all DASH/FLV media candidates to a specific host
or host:port, and `--force-replace-host` to rewrite all DASH/FLV media candidates to the fallback
host even when they are not PCDN-like. When `--upos-host` is present, it takes precedence over the
PCDN setting.

Use repeatable `--cdn-host <HOST>` values to try an ordered host pool for each media URL before
the configured fallback policy. `--cdn-host` cannot be combined with `--upos-host`. Add
`--cdn-probe` to measure up to eight media candidates with validated HTTP byte ranges (up to 64 KiB
per candidate) and try successful candidates in measured throughput order. Candidates that cannot
be probed remain available as download fallbacks. If the media plan omits a size, probing first
uses a bounded `bytes=0-0` request to discover the total length. For example:

```sh
bbdown download av170001 --cdn-host edge-a.example --cdn-host edge-b.example --cdn-probe --cdn-parallel 4
```

`bbdown cdn list` shows the bundled CCB regions and host counts; add `--region overseas` to list
its hosts. Select one region explicitly with `--cdn-preset <REGION>`; `overseas` is an alias for
the catalog's `海外` region. Presets are candidate lists, not claims that every host accepts a
particular signed media URL. To inspect
current Range reachability and sampled throughput without downloading a full file, use a public video
input with `bbdown cdn probe <VIDEO> --preset overseas`. The probe reports at most eight hosts per
invocation; use `--offset <N>` to inspect later entries. It never prints signed media URL queries.
For ordinary sequential downloads, a preset tries one CDN host before the donor's normal media
candidate; remaining preset hosts stay available if that route fails. The normal candidate still
obeys `--allow-pcdn` and host-replacement policy. Optional probe ranking may reorder the first
eight candidates, but does not place the full regional catalog ahead of the donor route.

For example:

```sh
bbdown cdn list --region overseas
bbdown cdn probe https://www.bilibili.com/video/BV1QtjA6BEB8/ --preset overseas
bbdown download https://www.bilibili.com/video/BV1QtjA6BEB8/ --cdn-preset overseas --cdn-probe --cdn-parallel 4
```

`--cdn-parallel` accepts values from 2 to 8; its default is 1 (disabled). Explicitly enabling it
can issue concurrent Range requests even when only one candidate host is compatible; multi-host
sharding is used when multiple candidates pass compatibility checks. CDN probing and parallel
media transfer apply only to DASH/FLV media, require valid byte-range responses and a consistent
total length, and leave cover, subtitle, and danmaku sidecars unchanged. Existing partial files use
the regular resume path without probe reordering; symlink, multiply linked, or special-file targets
use the regular download path. On Unix, `--no-resume` can shard a fresh redownload over an existing
single-link regular file; non-Unix builds conservatively use the regular path for existing files. Sharding
uses candidates with the same signed path and query, total size,
and initial byte sample, then downloads each chunk once from a selected CDN into a temporary file.
The downloader checks each Range response and falls back to the regular candidate path on failure.
An equal sample and size do not prove that later bytes match across CDNs; this faster mode does not
perform full content comparison. If an edge differs after the sampled prefix, the completed file
can silently combine bytes from different versions. Probing and parallel transfer do not guarantee
a speedup. A rewritten host is not proof that another CDN accepts the signed URL. Probe diagnostics
do not record signed URL query strings. After a complete sharded file is published,
`--progress-json` emits `cdn_shard_completed` with each shard's source `host` and `bytes`;
summing those events by host shows the published file's transfer distribution. A failed sharded
attempt emits no progress for discarded staging bytes. The event excludes signed URL paths and queries.

### Re-running the opt-in live CDN benchmark

See the [CDN benchmark measurement notes](https://github.com/Joey-Project/BBDown-rust/blob/master/docs/cdn-benchmark.md) for the distinction between consumed
response-body bytes, published shard bytes, and the limits of the current sample.

The ignored integration harness in `crates/bbdown/tests/cdn_benchmark.rs` makes public HTTP
requests only when explicitly run. Each invocation resolves one supplied public video fixture and
compares a fixed-host sequential baseline, four-way ranges on that same host, and four-way ranges
across multiple hosts. Each group uses a fresh output directory, no resume, no mux, and one ordinary
download attempt; Range chunk retries and whole-file fallback remain observable within it. The harness
allows representations up to 256 MiB, one to three repetitions, at
most four candidate hosts, and 300-second download requests. If the plan omits size, it uses one
shared donor-only probe capped at 64 KiB, with a five-second probe deadline. A 45-minute deadline
covers resolution and all repetitions; the cumulative consumed-body and observed-request-ID limits
are 3 GiB and 16,384. Cleanup has a five-second grace period. Crossing or in-flight response chunks
may exceed the body limit, and cancellation/cleanup can extend elapsed time; these limits do not cap
wire traffic. Run from the repository root, for example:

```sh
BBDOWN_CDN_BENCHMARK_URL='https://www.bilibili.com/video/BV1uW4y1s7zN/' \
BBDOWN_CDN_BENCHMARK_SAMPLE=small \
BBDOWN_CDN_BENCHMARK_ENTRY=1 \
BBDOWN_CDN_BENCHMARK_REPETITIONS=1 \
BBDOWN_CDN_BENCHMARK_ORDER_OFFSET=0 \
BBDOWN_CDN_BENCHMARK_FIXED_HOST=upos-sz-mirroraliov.bilivideo.com \
BBDOWN_CDN_BENCHMARK_HOSTS=upos-sz-mirroraliov.bilivideo.com,upos-hz-mirrorakam.akamaized.net,upos-sz-mirror08h.bilivideo.com \
cargo test -p bbdown-core --test cdn_benchmark -- --ignored --nocapture
```

Run the command separately for `BV1QtjA6BEB8`, changing the URL and sample label to benchmark the
large representation. Set `BBDOWN_CDN_BENCHMARK_ORDER_OFFSET` to 0, 1, or 2 to choose the first
group: baseline, same-host ranges, or multi-host ranges. Each repetition rotates the order again.
Each JSON record includes order, `started_at_epoch_ms`, `fixed_host`, `candidate_hosts`,
`request_timeout_secs`, size source and probe cost, output SHA-256, published shard bytes by host,
`transfer_bytes_by_host_phase` and `transfer_activity_by_host_phase`, observed request IDs and
completed outcomes, typed transfer diagnostics, budget counters, fallback status, and validity
reasons. The byte and activity fields cover only the current group. When needed, shared size-probe
measurements appear in separate `size_probe_transfer_*` fields on each record for reference; they
are excluded from group totals and should not be summed across records. The run-wide budget counts
that shared probe once. The harness exits unsuccessfully if any three-group sample is invalid:
outputs must have matching size and digest, both Range groups must publish exactly the declared size
without whole-file fallback, and the multi-host group must use at least two hosts. Small fixtures
may have fewer actual lanes than requested: the 1,644,777-byte sample has only two 1 MiB chunks, so
four-way mode can use at most two lanes.

Transfer byte fields sum application-consumed, decoded media response-body chunks by host and phase;
they exclude API/auth bodies, headers, and transport framing, so they are not wire-byte counts.
`RequestFinished.bytes_received` is the request's final watermark, not another increment to add to
`TransferBytesReceived.bytes_delta`. Published `cdn_shard_completed` bytes are a separate count.
Diagnostics report candidate selection/exclusion, retries, fallback, and request outcomes. Request
IDs seen in body or diagnostic events are a lower bound because the harness has no request-start
event; completed outcomes are reported separately. `transfer_activity_by_host_phase` and
`observed_at_elapsed_ms` show when body or phase-tagged diagnostic events were observed relative to
the collector. They omit connection and response-header wait, so they are not full request latency
and concurrent host spans must not be added. Matching output SHA-256 values establish equality of
these output samples, while matching sizes and sampled prefixes do not prove whole-file identity
across hosts.
The completed comparison covered two representation sizes in two short morning windows and 18
successful downloads. The observed results varied by host, size, and time; they do not establish a
stable speedup, an all-day or multi-location performance distribution, or a default route policy.
The public video requests in this opt-in benchmark require no credentials.

The following is BBDown's download flow; it does not describe browser playback. It combines the
optional restricted-area PGC resolution fallback with CDN selection, transfer, and optional muxing:

```mermaid
flowchart TD
    A[Video or episode input] --> B[Resolve media URLs through an official media API]
    B -->|PGC area restriction and proxy configured| C[Try selected BiliRoaming-compatible resolver]
    B -->|Resolved| D[Use selected representation URLs]
    C --> D
    D --> E[Add original and fallback URLs plus selected CDN hosts]
    E --> F{--cdn-probe enabled or --cdn-parallel greater than 1?}
    F -->|Yes| G[Probe up to eight candidates: up to 64 KiB each]
    F -->|No| H[Keep configured candidate order]
    G --> I{Parallel enabled, media eligible, and at least one compatible CDN host?}
    H --> J[Regular download or resume]
    I -->|Yes| K[Download 1 MiB shards over 2–8 lanes after 16 KiB samples; cross-CDN only if multiple hosts qualify]
    I -->|No| J
    K -->|Recoverable failure| J
    K -->|Cancelled or fatal target error| X[Stop with error]
    J --> L[Media download complete]
    K --> L
    L --> M{Mux requested?}
    M -->|Yes| N[Optional audio/video mux]
    M -->|No| O[Downloaded media]
```

If size is unknown, candidate probing first uses `bytes=0-0` to discover the total length, then
samples `bytes=1-65535`; together these requests read at most 64 KiB, or less for shorter media.
Sharding has separate 16 KiB compatibility samples and falls back to regular download when its
eligibility checks fail or a shard failure is recoverable.

Downloads resume partial files by default with HTTP range requests and validate `Content-Range`
plus advertised media sizes when the plan provides them. Use `--no-resume` to force a fresh write;
failed fresh writes preserve any existing target. If a server ignores a resume range, the old
partial is replaced from a temporary full retry after available length checks pass; without a
length signal, the full retry is rejected so the existing file is preserved. Retry behavior is
bounded by `--retry-attempts` and `--retry-backoff-ms`. Entry directories include content
identity, and DASH media filenames include stream metadata identity, so same-title videos and
different codec variants do not share the same resume target. Media downloads that complete without
writing any bytes are rejected.

Use `--archive-file <path>` when a caller wants duplicate preflight and a durable record of
completed downloads. The archive is a local JSON file keyed by content identity; it records output
paths, entry ids, sidecar paths, mux output paths, and completion timestamps, but it does not store
media URLs or credentials. Output, sidecar, and mux paths are stored as absolute paths at record
time so the archive can be reused from another working directory. Entry identity uses stable
aid/cid media ids, so the same PGC episode can still match when later planned through its BV/av URL
even if one form lacks a BVID. When a planned content key, entry identity, or archive output
directory already exists, the CLI needs a duplicate decision:

- `--on-duplicate replace` removes the existing planned output directory or file before a fresh
  download and replaces stale archive records that pointed at that output path.
- `--on-duplicate keep-both` writes to the next available suffixed output directory such as
  `Mock video (2)` and preserves prior archive records, including archive-only records whose old
  output directory is no longer present on disk.
- `--on-duplicate cancel` stops before downloading and, with `--json`, prints
  `{"status":"canceled","preflight":...}` so automation can inspect existing records and output
  conflicts.

Without an explicit decision, human TTY mode prompts on stderr. `--json` mode and non-TTY mode never
prompt; they fail with instructions to pass `--on-duplicate` instead. Without `--archive-file`,
download behavior is unchanged and no duplicate preflight runs. `--archive-file` must point to a JSON
file path that does not overlap the chosen output directory for the selected content and duplicate
decision; for `keep-both`, that check is applied to the actual suffixed output directory. If
`--archive-file` is a symlink, saves update the symlink target so multiple callers can share one
archive path without forking history. The CLI also rechecks the archive-file guard against the
actual output directory reported by the executor before saving the archive.

Use `bbdown danmaku update <input> --archive-file <path>` to refresh danmaku sidecars for entries
that already have archive records. The command resolves the current input and selection, matches
archive entries by stable aid/cid identity, downloads the latest XML danmaku payload for each match,
and append-merges only new `<d ...>...</d>` comments into `danmaku.xml`. Existing comments are kept
in their original order, fetched duplicates are ignored, and new comments are inserted before the
XML root close tag when one is present. The command then regenerates selected derived formats such
as `danmaku.ass` from the merged XML and saves updated sidecar paths back to the archive.

XML is always the canonical update target, even when only `--danmaku-format ass` is requested; ASS
is regenerated from the merged XML. `--select` follows the same selection syntax as `download`, so
batch inputs can update one page, a range, `latest`, or `all` as appropriate for the input type. The
archive file must not overlap the updated sidecar paths, and `--json` prints a typed report with
per-entry existing, fetched, and appended comment counts.

The default `--update-policy legacy` keeps this behavior for compatibility. Opt into
`--update-policy preserve` to retain XML history and append only fetched comments that do not match
it. A positive decimal `p[7]` comment id is the preferred identity and is canonicalized across
leading zeros: the same id remains matched when fetched metadata or text changes, while a different
id is appended even if its text matches. Missing, zero, or invalid ids fall back to the complete
`p` attribute and decoded text. Only `<d>` elements without a namespace or in the `<i>` root's
namespace participate in matching and ASS rendering. Existing elements in unrelated namespaces
remain preserved as unknown XML. Appended comments carry required namespace declarations from
the fetched document; compatible root namespaces can use different prefixes or default declarations.
Appending between different root namespaces fails. XML remains the canonical source. Every selected
ASS file is regenerated from the complete merged XML, so custom ASS styles and events are not retained. If the
archive has no XML baseline, old ASS events are not used as history; output is generated from the
fetched XML payload. Strict mode stages the selected sidecars and archive JSON as one publication
group, and its ASS statistics report generated event counts separately from XML comment counts.
Replacement and recovery retain existing Unix mode bits or the portable read-only setting.
On Windows, replacement temporarily clears a target's read-only attribute for deletion and
restores the captured attribute when recovering from failure.
Detected errors leave originals in place and identify recovery files when rollback cannot finish.
This does not promise crash or power-loss atomicity across files. For synchronized folders such as
File Provider directories, coordinate concurrent writers and materialization around the command.

```bash
bbdown danmaku update av170001 --archive-file downloads/archive.json \
  --danmaku-format xml,ass --update-policy preserve --json
```

`--request-timeout-seconds` applies to API requests. Media body reads use
`--download-idle-timeout-seconds`; pass `0` to disable that idle timeout.

By default, `download` uses `ffmpeg` to mux media into MP4. Use `--mux-format mkv` for Matroska,
`--ffmpeg <path>` to choose a binary, or `--no-mux` to keep the downloaded media files. The
`--mux-format` option applies to a full download with muxing enabled. FFmpeg stream-copies the
tracks into the chosen container. A mux rerun stages and validates the output before replacing
the final file.
When a plan entry contains chapters and ffmpeg muxing is enabled, BBDown writes those chapters into
the muxed file through a temporary ffmetadata input. The JSON download report includes
`mux.chapter_count` for the number of chapters handed to ffmpeg.

## Credentials

Import credentials when an endpoint requires account access:

```bash
bbdown auth import-cookie --stdin
bbdown auth import-access-key --stdin
bbdown auth login-access-key --stdin < balh-callback.txt
bbdown auth login-access-key --file balh-callback.txt
bbdown auth renew-access-key --json
bbdown auth renew-access-key --stdin < balh-callback.txt
bbdown auth login-web
bbdown auth login-tv
bbdown auth renew-web --json
bbdown auth renew-tv --json
bbdown auth status
bbdown auth status --profiles
bbdown auth status --profiles --all-profiles
bbdown auth switch intl
bbdown auth health --json
bbdown auth health --all-profiles
bbdown auth health --json --all-profiles
bbdown auth logout
```

Secret import commands also read `BBDOWN_COOKIE` and `BBDOWN_ACCESS_KEY` when no input flag is
provided. Use `--credential-file <path>` to isolate test credentials from the default platform
config path. `auth login-access-key` prints a BiliPlus/BALH-compatible authorization URL plus
`qr_payload`, then reads a pasted `balh-login-credentials:` message or callback URL/query from
`--stdin` or `--file`, then saves the resulting generic intl/Bstar access key. It does not offer an
interactive paste prompt because terminal echo can expose token values in scrollback; `--stdin`
must be piped or redirected and will reject terminal stdin, and `--file` rejects terminal-backed
paths. The command never consumes implicit stdin; pass `--stdin` for pipes or redirects. Use
`--message-origin` when ingesting browser `postMessage` data so the sender origin is checked against
the login ticket; trusted manual callback URL/query input does not need that flag. Use `--auth-base`
and `--callback-origin` for compatible mocks or deployments.
Use `--credential-profile <name>` when one command should target a non-default account. Use
`auth switch <name>` to persistently set an existing profile, or the current default profile, as the
default account for later commands; it does not create new empty profiles.
When the access-key callback includes `oauth_expires_at`, `expires_at`, or `expires_in`, the CLI
records the derived lifecycle expiry metadata in the selected credential profile. It also records
whether a refresh token was present without storing that token value in lifecycle metadata. When the
callback includes a refresh token, the CLI stores the raw refresh secret separately in
`profile_secrets.<profile>.access_key.<provider>` inside the same private credential file; this
plaintext provider section is used only for future token refresh and is redacted from status, health,
debug, and JSON command output.
Use `auth renew-access-key` when automation needs a profile-aware access-key renewal decision. The
command first evaluates the selected profile with the same lifecycle policy as `auth status`; fresh
credentials emit a `no_action` decision, while missing, unknown, stale, expiring, expired, or
`--force` credentials emit a reauthorization decision and a new BiliPlus/BALH ticket. With `--json`,
the event order is `decision`, then `ticket` when reauthorization is needed, then `saved` when
`--stdin` or `--file` supplies callback data. Without callback input the command stops after the
ticket so callers can render the URL or `qr_payload` and collect the browser handoff separately.
The decision includes `automatic_refresh_readiness`; `metadata_only_refresh_token` means the
previous callback reported a refresh token before provider secrets were stored, while `ready` means
the selected provider has a saved refresh secret, refresh provider, and any keypair required by that
provider. When an expired, expiring, stale, or unknown selected access key is `ready`, and the user
did not pass `--force`, `--stdin`, or `--file`, the CLI first tries provider-specific automatic
refresh. With `--json`, successful automatic refresh emits `decision`, `refreshed`, and `saved`
events without printing raw tokens. If refresh fails, the CLI emits `refresh_failed` and falls back
to the normal authorization ticket so callers can prompt the user without losing the old credential.
If another cooperating process changes the current selected profile name before an access-key
browser handoff is saved, or changes that profile's credential or refresh-secret state before the
older refresh response is saved, the CLI emits `refresh_skipped` with `reason=profile_changed` and
leaves the current store untouched. Direct
`auth renew-access-key` / `auth renew-web` / `auth renew-tv` commands treat that stale save as a
failed renewal and exit non-zero; media preflight re-evaluates the current profile before deciding
whether to continue.
WEB QR and TV QR login can also return refresh tokens. The CLI stores those values as plaintext
selected-profile secrets under `profile_secrets.<profile>.cookie` and
`profile_secrets.<profile>.tv_access_key`, while lifecycle metadata stores only source, acquisition
time, optional expiry, and refresh-token presence. Use `auth renew-web` to refresh a saved WEB
cookie and `auth renew-tv` to refresh a saved TV token. With `--json`, both commands emit a
`decision` event, then `refreshed` and `saved` when non-interactive refresh succeeds. If the selected
profile is fresh, they emit only `no_action`; if the profile has no stored refresh secret, they emit
a redacted `refresh_failed` event and exit non-zero instead of prompting for login. If Bilibili says
the selected WEB cookie does not need refresh yet, `auth renew-web --json` emits
`refresh_not_needed` and does not rewrite the stored credential or lifecycle acquisition timestamp;
it records a new lifecycle checked timestamp so later preflight checks do not repeatedly treat the
same confirmed cookie as stale.
Stored WEB/TV refresh server failures also emit `refresh_failed` and exit non-zero because these
commands do not have an interactive fallback flow.
All credential import, access-key login, and access-key renewal writes are selected-profile updates:
the CLI reloads the latest profile document under a cooperative credential-store lock, merges only
the chosen profile, then writes the private file back. Other profiles, unrelated credential kinds,
and provider refresh secrets that were updated by another cooperating process are preserved. Stale
lock files whose owner process can be confirmed gone, plus older lock files without owner-pid
metadata, are automatically reclaimed after a short recovery window; still-running or unverifiable
owners are not reclaimed. Lock
acquisition and stale reclaim are serialized by the same companion guard. Each write checks that its
lock token is still current after the temporary file is written and immediately before replacing the
credential file, and lock release checks the same token before deletion, so a live writer cannot
overwrite a newer store after being reclaimed or remove a newer writer's lock after recovery.
Use the global `--credential-preflight warn|fail|renew` option with `plan`, `playback`, or
`download` when a media request should check the selected profile before resolving streams.
Preflight derives the expected credential requirements from the selected request path: WEB playurl
treats cookies as optional so anonymous public videos still work, and stale optional WEB playurl
cookie metadata is warning-only. Account-scoped feed inputs such as history, watch-later, and
following require a WEB cookie before the resolver hits their authenticated APIs. Public space
dynamic pages can run anonymously and do not add the required-cookie preflight. TV
playurl requires `tv_access_key`, APP playurl accepts either generic `access_key` or
`tv_access_key`, and the selected profile's access-key provider decides the tie-breaker: Bilibili main/BALH
generic keys are checked before TV keys, while `bili_intl_oauth2` keys and legacy profiles with no
provider metadata yield to TV keys. Restricted-area proxy fallback checks generic `access_key` only when that key is configured for
an input where proxy fallback may run. Missing generic keys do not block restricted-area proxy URLs
that authenticate themselves or allow anonymous fallback. A valid explicit `search:<keyword>`
selection may resolve to PGC, so it receives the same restricted-proxy preflight when proxies are
configured and a generic key is present; a missing key remains optional, and invalid selections are
rejected before credential preflight. Intl/Bstar episode media and subtitle
paths require the generic `access_key` used by the official intl metadata, playurl, and subtitle
requests. Cover-only and danmaku-only intl episode downloads skip this access-key preflight because
they only need metadata and sidecar endpoints; if an access key is present, metadata requests still
include it.
Short links are resolved to their final supported input kind before this decision. Fixed-source
inputs such as intl/Bstar and PUGV/cheese do not inherit the global TV/APP playurl credential
requirements.
`download --only subtitle|danmaku|cover` skips TV/APP/restricted-proxy stream preflight because
those modes do not resolve media streams. `warn` writes diagnostics to stderr and continues, `fail`
aborts before network stream resolution when a required credential is missing or has non-fresh
lifecycle metadata, and `renew` first tries automatic refresh for selected WEB cookie, selected TV
`tv_access_key`, or generic access-key credentials when their profile metadata is non-fresh and a
matching refresh secret is stored. Preflight never writes to stdout, so `--json` output remains a
single JSON plan, playback plan, or download report. `download --progress-json` suppresses plaintext preflight
diagnostics, but the final CLI error line may still be written to stderr on failure; wrappers should
parse only JSON object lines. In `renew` mode, missing required non-access-key credentials still stop
generic access-key auto-refresh, and any missing required credential that the current refresh cannot
repair stops unrelated refresh attempts. Present credentials with stale, expiring, expired, or
unknown lifecycle metadata can be refreshed before the request when a matching refresh secret is
available; otherwise they do not prevent refreshing a ready generic access key, and the subsequent
request still proves whether those credentials work. Stored credential values are trimmed before
request use, and whitespace-only values are treated as missing. For archive downloads, when the
initial plan succeeds, `renew` completes stored credential refresh and replanning before duplicate
handling so duplicate decisions use the fresh plan. `--on-duplicate cancel` still stops before
media download and archive writes, but it can call refresh endpoints and update saved WEB/TV
credentials when they are refreshable. If initial archive planning fails with an auth-like
credential error, the CLI refreshes a ready generic access key and retries planning once before
reporting the failure, including cases where local lifecycle metadata had still considered the key
fresh. Tune the local lifecycle policy with global `--credential-stale-after-seconds` and
`--credential-expiring-within-seconds`, or the equivalent `BBDOWN_CREDENTIAL_PREFLIGHT`,
`BBDOWN_CREDENTIAL_STALE_AFTER_SECONDS`, and `BBDOWN_CREDENTIAL_EXPIRING_WITHIN_SECONDS`
environment variables.
`auth login-web` and `auth login-tv` print the login URL and display a QR code in terminals with
enough space, including when `NO_COLOR` is set. If the terminal is too small, enlarge it or use
`--qr-output login.svg`. This option saves a new SVG for scanning and works when output is redirected
or `--json` is enabled. `auth login-web` saves a cookie after scan confirmation. `auth login-tv`
saves a TV-specific access key for future TV/app flows without overwriting the generic intl/Bstar
access key imported or acquired through the generic access-key commands. With `--json`, login
commands print newline-delimited JSON events: `ticket`
includes the login URL plus `qr_payload` before polling or handoff, and `saved` includes only
redacted credential booleans. For current WEB and TV login flows, `qr_payload` is the same URL and
can be rendered directly as a QR code by embedding projects. Treat login URLs, QR payloads, and
exported QR files as temporary login secrets because they contain login handoff state. Token values
are not printed by status or the `saved` JSON event.
WEB and TV QR login record lifecycle source and acquisition time, but only record an expiry when the
upstream response provides a reliable expiry field. When QR polling returns refresh metadata, the CLI
saves the raw refresh token as a profile secret for later `auth renew-web`, `auth renew-tv`, or
preflight renewal without exposing it through status or saved JSON output.

`auth status` keeps the legacy selected-profile JSON shape and only reports redacted credential
booleans; whitespace-only stored credential values are reported as missing. Add `--profiles` to
include the selected credential profile name, whether each reported profile is the default or
selected profile, local lifecycle status, per-credential lifecycle
metadata, and non-secret guidance. Add `--all-profiles` to report every saved profile; without it,
the profile output is limited to the selected profile. `--stale-after-seconds` and
`--expiring-within-seconds` tune the local lifecycle policy for status and human health guidance.
`auth switch <name>` changes which profile counts as the default account in future commands, while
`--credential-profile <name>` still overrides the selected profile for only that process. Switching
to the current default profile is allowed as a no-op even before any credentials have been saved.

Use `auth health` to diagnose configured credentials without exposing secret values. The command
checks the WEB cookie against the web nav endpoint and checks both the generic `access_key` and TV
`tv_access_key` through the OAuth info endpoint as signed `access_key` app query values. JSON output
is a typed report with `kind` for the credential slot, `scope` for the checked consumer, and
per-probe `missing`, `valid`, `rejected`, or `request_failed` statuses plus sanitized API
codes/messages. Generic token probes currently cover the intl/Bstar scope and use
`--passport-base`; they do not prove the same token is usable for every APP gRPC or proxy consumer.
TV token refresh follows `--tv-passport-poll-base` when a TV passport override is supplied, while
keeping `--passport-base` compatibility otherwise. TV token probes use `--tv-passport-poll-base`,
which follows `--tv-passport-base` when only that TV override is supplied.
For human-readable output, `auth health` also prints lifecycle and health guidance when a configured
credential is stale, expired, rejected, or could not be checked. Use `auth health --all-profiles` to
run the same network probes for every saved profile. With `--json --all-profiles`, the output wraps
each profile's redacted lifecycle status, health report, compact health summary, and guidance in a
single `profiles` array for downstream UI.

## Endpoint Overrides

The CLI accepts endpoint overrides for mock tests and future resolver chains:

```bash
bbdown --api-base http://127.0.0.1:8080 plan av170001 --json
bbdown --pgc-base http://127.0.0.1:8080 --api-base http://127.0.0.1:8080 plan ep267851 --json
bbdown --intl-base http://127.0.0.1:8080 plan https://www.bilibili.tv/en/play/34613/341736 --json
bbdown --comment-base http://127.0.0.1:8080 download av170001 --output-dir downloads
bbdown --passport-base http://127.0.0.1:8080 auth login-web
bbdown --passport-base http://127.0.0.1:8080 auth renew-access-key --json
bbdown --intl-passport-base http://127.0.0.1:8080 auth renew-access-key --json
bbdown --tv-passport-base http://127.0.0.1:8080 auth login-tv
bbdown --tv-passport-base http://127.0.0.1:8080 --tv-passport-poll-base http://127.0.0.1:8081 auth login-tv
bbdown auth login-access-key --auth-base http://127.0.0.1:8080 --callback-origin http://127.0.0.1:3000 --stdin < balh-callback.txt
```

Current intl support uses official intl metadata/subtitle endpoints and the official signed intl OGV
playurl endpoint with the configured access key when present. Danmaku XML downloads use the
configurable comment endpoint. WEB QR login, generic token-health probes, and Bilibili main OAuth2
access-key refresh use `--passport-base`. BiliIntl OAuth2 access-key refresh uses
`--intl-passport-base`. Main-provider `bili_tv` refresh secrets use the TV OAuth refresh path under
the configured `--tv-passport-poll-base` when a TV passport override is supplied, and otherwise keep
`--passport-base` compatibility.
TV QR generation uses `--tv-passport-base`; TV QR polling, TV token refresh, and TV token-health
probes use `--tv-passport-poll-base`. The CLI makes the TV poll base follow `--tv-passport-base`
when only that TV override is supplied; TV token refresh keeps `--passport-base` compatibility when
no TV override is supplied. Set `--tv-passport-poll-base` explicitly for split-host mocks or proxies.
TV playurl mode uses `--tv-api-base`; it is separate from the TV passport hosts used for TV QR login
and TV token refresh/health.
APP gRPC playurl mode uses `--app-grpc-base` for normal videos and `--app-pgc-grpc-base` for PGC
episodes; both APP gRPC defaults use `https://grpc.biliapi.net`, and both are separate from WEB,
TV, and intl HTTP endpoint overrides.

## Live E2E Samples

`just live-e2e` is a local-only validation gate for real Bilibili samples. It is not part of default
CI because the results depend on network, account, token, and regional eligibility. The recipe
requires an ignored `live-e2e.samples.json` manifest in the repository root; use
`live-e2e.samples.example.json` as the tracked shape.

For `just live-e2e` cases, `credential_file` may point to a legacy flat BBDown credential file, a
flat Telegram Video Downloader credential file, or a versioned BBDown credential store. An optional
`credential_profile` selects a profile in the chosen store; case-level `credential_file` and
`credential_profile` each override the manifest-level value independently. If no profile is given,
the selected store's default profile is used. Empty or unknown profiles, a missing file when a
profile is explicit, and empty or corrupt stores fail rather than silently falling back to anonymous
access. With no explicit credential source or profile, anonymous cases remain allowed. The optional
`access_key_file` reads a plain-text generic key; a case-level file overrides the manifest-level file,
and its non-empty trimmed value overrides `access_key` from the selected profile.

The source credential file is read-only. For each case, the harness writes the selected profile's
cookie, generic access key, and TV access key to an isolated temporary credential store; other
profiles and credential lifecycle metadata are not copied. It strips CLI override environment
variables before running the real `bbdown` binary. The manifest can also set
`request_timeout_seconds` and configure restricted proxy candidates with the same area names used by
the CLI. `restricted_api_proxy_all_areas`
and `restricted_area_proxy_all_areas` expand each listed URL to `cn`, `th`, `hk`, and `tw`
candidates. Each case declares a `kind`, `url`, optional `selection`, optional restricted-area hint,
actions such as `info` or `plan`, and expected JSON shape. Unknown manifest fields are rejected so
typoed expectation keys fail fast instead of silently weakening the live gate.
Use `allowed_plan_sources` to reject unexpected sources, and `required_plan_sources` when a source
must appear at least once. For restricted samples that depend on mutable account or regional
eligibility, a case may set `allow_plan_error: true` with `plan_error_contains`: a successful `plan`
must still match the stream assertions, while a restricted failure must be an access-restricted
failure and must contain the listed diagnostics.

### Anonymous PGC metadata cases

`live-e2e.pgc-metadata.samples.example.json` is a metadata-only set of `info` cases for `ep664928`,
`ss42513`, and `md28338980`. It demonstrates `pgc_metadata_service` with the `season` capability
for episode and season inputs, and both `season` and `media-review` for a media input. The example
expects the same 58-episode season and its main episode group. Its `.invalid` service URL is a
placeholder; select a service that actually supports the declared endpoint and response shape.
The complete JSON document has a top-level 10-second request timeout and three cases. Each case's
`expect.season` checks `season_id`, `media_id`, `min_episodes`, `selected_episode_ids`, `group_count`,
and ordered `groups` with kind, title, source ID, and episode IDs. A case may set the optional
`pgc_metadata_service.max_response_bytes` cap.

For an isolated run, place a dedicated `live-e2e.samples.json` containing only these cases in a
private working directory, leaving any existing ignored manifest untouched. After building the test
binary, run it from the private directory with the exact test filter
`live_manifest_cases --ignored --exact`. Cargo prints the executable path for `--no-run`:

```bash
cargo test -p bbdown-cli --test live_e2e --locked --no-run
cd /path/to/private-run-directory
env CARGO_BIN_EXE_bbdown=/absolute/path/to/repo/target/debug/bbdown \
  /absolute/path/printed/by/cargo live_manifest_cases --ignored --exact
```

Cargo normally supplies `CARGO_BIN_EXE_bbdown` to integration tests; when launching the test binary
directly, set it to the built CLI executable as shown. Copy the complete example JSON document as the
private manifest and replace the placeholder service base before running it.

These cases run `info` only. The metadata service route sends anonymous requests, does not follow
redirects or fall back to another metadata endpoint, and bounds each decoded response to 8 MiB by
default. This does not validate playurl, playback, media access, or future service availability.

To check the independent PGC Web playurl routes against the curated restricted episode
`ep664928`, run the opt-in API test below. It reads the selected restricted PGC case from the
ignored manifest and requires one HK API proxy, a Web cookie, and a generic access key. Set
`BBDOWN_PGC_LIVE_CREDENTIAL_FILE` if the manifest's credential path is stale; this replaces the
credential source, while profile selection still follows the case-level or manifest-level setting, or
the store default when neither is set. `OfficialOnly` must either produce playable
`PgcWeb` entries or report an explicit area restriction. `ProxyOnly` must produce playable
`PgcProxy` entries without an official playurl attempt. The test plans playback only and does not
download media. The cookie is sent to Bilibili's official endpoints; the generic access key may be
sent to the selected proxy.

```bash
BBDOWN_PGC_LIVE_CREDENTIAL_FILE='/path/to/credentials.json' \
  cargo test -p bbdown-cli --test live_e2e live_pgc_web_playurl_routes_for_restricted_episode \
  --locked --offline -- --ignored --exact
```

## Restricted-Area Proxies

The tool includes an optional historical public resolver directory, but does not contact any
resolver by default. Use `bbdown resolver list` to inspect it and explicitly select a named server
with `--resolver <NAME>`; `bbdown resolver probe <EPISODE> --server <NAME>` checks one selected
server at runtime and reports whether the PGC proxy path was exercised. The probe ignores other
configured proxy candidates, including ones supplied through environment variables. For normal
commands, global `--resolver` puts the selected server before configured proxies, which remain
fallbacks. Catalog entries may be unavailable or incompatible with the API-path route. Selecting a
third-party server may send the
episode ID, requested area, and an imported generic access key to that server. You can continue to
configure your own proxy with the existing flags.
PGC playurl fallback is attempted only after the official PGC playurl response reports a
region/area restriction, or after APP gRPC mode reports a permission-denied status or preview-only
PGC response-body signal. Other official failures, such as VIP/paywall errors, parse failures, or
network errors, keep their original error instead of trying proxy hosts.

```bash
bbdown --restricted-area hk --restricted-area-proxy hk=https://proxy.example/playurl plan ep267851 --json
bbdown --restricted-api-proxy tw=https://proxy.example/bili/api plan ss26801 --select latest --json
# A self-hosted BiliRoaming-compatible API-path service
bbdown --restricted-api-proxy hk=https://your-server.example/bili/api plan ep267851 --json
bbdown resolver list
bbdown --restricted-area hk resolver probe ep664928 --server atri
bbdown --restricted-area hk --resolver atri plan ep664928 --json
```

Proxy specs use `area=url` or a bare URL. Supported areas are `cn`, `th`, `hk`, and `tw`. Bare URLs
are generic candidates. `--restricted-area <area>` is a hint that moves matching candidates to the
front. Without a hint, ordering is generic, `cn`, `th`, `hk`, then `tw`, with duplicates removed.
Repeated command-line proxy flags preserve declaration order within the same area priority.
When command-line and environment proxy values are both present, command-line candidates are tried
first, followed by environment playurl proxies and then environment API-path proxies. Each source
group is ordered by area hint, generic candidates, then fixed area order.

`--restricted-area-proxy` targets BBDown/BiliPlus-style HTTP(S) playurl proxy endpoints where the
original PGC playurl query is sent to the configured URL. `--restricted-api-proxy` targets HTTP(S)
proxies that mirror `api.bilibili.com` path layout, so the CLI calls `/pgc/player/web/playurl`
below that base URL first, matching common BALH-style API proxy hosts, then falls back to
`/pgc/player/web/v2/playurl` for API proxies that implemented the older path.
If the configured API proxy base URL already contains a query string, that query is preserved before
the PGC playurl parameters are appended. Proxy responses may be wrapped in `data` / `result`, or may
return helper-style top-level `dash` / `durl`, `timelength`, and quality metadata; legacy string
status fields such as `result: "suee"` are tolerated. Both flags may be repeated.
`BBDOWN_RESTRICTED_AREA_PROXY` and `BBDOWN_RESTRICTED_API_PROXY` also accept comma-separated lists.
A self-hosted BiliRoaming-compatible service can be configured by its API root with
`--restricted-api-proxy`. BBDown requests `/pgc/player/web/playurl` with `area`, `ep_id`, and an
optional generic `access_key`. The bundled public resolver names are never selected implicitly;
account/region eligibility and authorization depend on the upstream and service, so availability is
not guaranteed.
Signed media URLs from the service are passed unchanged to the downstream downloader or player.

If a generic access key was imported with `auth import-access-key`, proxy playurl requests include
it as `access_key`. Bilibili cookies are not forwarded to restricted-area proxy hosts. Resolver
diagnostics record the official failure and proxy attempts, but endpoint fields are reduced to URL
origins and sensitive error-message values are redacted so token values are not printed.
