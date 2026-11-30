[ English | [简体中文](embedding.zh-CN.md) ]

# Embedding Guide

## Scope

The `bbdown_core` crate, published as the `bbdown-core` package, is the integration surface for Rust
projects that need typed Bilibili metadata, download plans, media downloads, subtitle sidecars,
danmaku sidecars, QR login state, batch collection parsing, and restricted-area proxy diagnostics
without shelling out to the CLI.

Version `0.9.0` includes CDN transfer diagnostics and WBI-signed personal-space
dynamic feed requests, including continuation pages. The published `0.8.0` release includes staged
preserving danmaku refresh and explicit credential-account identity checks. The earlier `0.7.0`
release added explicit CDN host pools, probing, and parallel transfer options plus an independent
PGC Web playurl route selector. These network actions remain caller-selected; the crate does not
automatically route requests from the bundled CLI catalogs.
Per-video related-recommendation and bounded metadata-page APIs were introduced in `bbdown-core`
`0.10.0`. Use the `0.10` dependency line for these APIs; version `0.9.0` does not include them. If
the `0.10.0` registry package is not available, use the matching source checkout or a local path
dependency.
The `0.11.0` source release adds the `VideoSearchQuery`, PGC timetable and index, popular-video,
and ranking metadata APIs. It also includes domestic PGC season episode groups and selected-search-row
PGC recognition. Check [crates.io](https://crates.io/crates/bbdown-core) for package availability;
the [official releases](https://github.com/Joey-Project/BBDown-rust/releases) page lists CLI archives.
Prefer constructors and builder-style APIs for configuration, and treat metadata and plan
structs as read-only output surfaces. This keeps embedding code resilient when new fields are added
while the crate matures.

## Planning Only

Use `BiliClient::plan_download` for raw CLI-style inputs, or parse an `Input` yourself and call
`BiliClient::plan`. When a UI or archive preflight is tied to a single-output mode, use
`BiliClient::plan_download_with_mode` or `BiliClient::plan_with_download_mode` so sidecar-only modes
do not require media stream resolution.

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, Selection};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let plan = client
        .plan_download("https://www.bilibili.com/video/BV1qt4y1X7TW", Some(Selection::Current))
        .await?;

    for entry in &plan.entries {
        println!("{}: {} streams", entry.title, entry.streams.videos.len());
        println!("chapters: {}", entry.chapters.len());
    }

    Ok(())
}
```

Season and media inputs require an explicit `Selection` unless the input itself identifies an
episode. This is intentional so libraries cannot accidentally plan a full season.

## Playback Request Specs

Use `BiliClient::plan_playback` when a player, cache server, or HTTP proxy needs selected media
request data instead of filesystem download execution. The returned `PlaybackPlan` is derived from
the same resolver path as `DownloadPlan`, so input parsing, selection, restricted-area fallback,
intl access, and selected stream source reporting remain aligned.

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, Selection};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let playback = client
        .plan_playback("BV1qt4y1X7TW", Some(Selection::Current))
        .await?;

    for entry in &playback.entries {
        for variant in &entry.variants {
            if let Some(video) = &variant.video {
                println!("{} {}", variant.id, video.url);
                println!("headers: {}", video.headers.len());
                println!("cache key: {}", video.cache_key.source_hash);
            }
        }
    }

    Ok(())
}
```

Each `PlaybackVariant` contains selected DASH video/audio request specs or FLV segment request specs.
`MediaRequestSpec` includes primary and backup URLs, HTTP headers, mime type, exact codec string
when the upstream surface provides one, codec-family metadata, optional audio `language` /
`language_doc` metadata, bandwidth, dimensions, duration, size, and a cache key.
`PlaybackVariant.selection_hints` includes an `avplayer` profile with `playable`,
`preferred`, `score`, exact `video_codec` / `audio_codec` strings when known, codec-family fields, a
`format_key`, and machine-readable reason codes. Downstream clients can use
`PlaybackCodecPreference` to rank variants by their own H.264, HEVC, AV1, or other codec order, then
verify exact codec strings when present before handing a request to a platform player. The cache
key hashes the source URL without exposing it in plaintext while preserving query-string resource
identity. `PlaybackEntry.cache_key` identifies the selected content, `PlaybackVariant.cache_key`
groups the media cache keys that make up one playable variant, `PlaybackEntry.abr.groups` lists
codec/mime-compatible switching groups in low-to-high level order, and `PlaybackVariant.abr` points
to the variant's group and level. A cache server can store fetched media by `MediaCacheKey`, keep
completed variants by `PlaybackVariantCacheKey`, and retain lower or previously visited compatible
levels while ABR policy moves up or down. The crate does not implement playback task state, HLS playlist generation,
segment serving, retention, cleanup, AVPlayer event/VOD playlist switching, or library
registration. Downstream players and cache servers own those responsibilities and can use
`PlaybackPlan` as their stable HTTP request contract.

For BBDown-compatible TV HTTP playurl resolution, set
`ClientConfig::with_playurl_mode(PlayurlMode::Tv)`, configure `EndpointConfig::with_tv_api_base`
when a mock or proxy is needed, and provide `Credentials::tv_access_key` when the TV endpoint
requires account access. TV mode currently applies to normal videos and PGC episodes.
For BBDown-compatible APP gRPC playurl resolution, set
`ClientConfig::with_playurl_mode(PlayurlMode::App)`. Configure
`EndpointConfig::with_app_grpc_base` for normal-video mocks or proxies and
`EndpointConfig::with_app_pgc_grpc_base` for PGC mocks or proxies. The normal-video default uses
`https://grpc.biliapi.net`; the PGC default uses the same gRPC host. APP mode uses Bilibili main/BALH
generic `Credentials::access_key` values before `Credentials::tv_access_key`; pass
`ClientConfig::with_access_key_provider(Some(AccessKeyProvider::BiliIntlOauth2))` when the generic
key came from intl OAuth so APP mode can prefer the TV key and only fall back to that generic key
when no TV key is available. Legacy credentials without provider metadata also keep the
TV-key-first APP behavior for compatibility. It emits `StreamSource::NormalApp` or
`StreamSource::PgcApp`, and
normalizes protobuf DASH/FLV media into
the same `StreamSet` and `PlaybackPlan` surfaces as the HTTP modes. PGC APP gRPC restricted or
preview-only signals still enter the configured restricted-area HTTP playurl proxy fallback when
they are carried by region-limit messages, APP permission-denied gRPC status, or PGC response-body
metadata. Proxy fallback
URLs only receive the generic `Credentials::access_key`. Non-zero gRPC status is checked from
initial headers and trailing metadata. APP DASH resolution and frame-rate metadata is preserved on
`MediaStream` / `PlaybackPlan` output. APP numeric codec ids are exposed as `codec_family` metadata
without fabricating exact MP4 codec strings. Multiple APP legacy FLV segment
qualities are reduced to one highest-quality segment set because the current `StreamSet` schema
represents legacy FLV as a single ordered segment list.

## Batch And Collection Inputs

`BiliClient::resolve_input` accepts CLI-style raw inputs such as B23 short links, `fav...`,
`mid...`, `collection...`, `series...`, `recommendations`, `related:<video>`, `history`, `watch-later`, `following`, canonical
favorite `/list/ml...` URLs, path-based `/medialist/.../ml...` URLs, space collection URLs, space
series URLs, the Bilibili homepage, the authenticated `/account/history`, `/watchlater`, and
`/list/watchlater` pages, and dynamic feed pages. Batch inputs resolve to
`ResolvedContent::Collection`, which carries full collection metadata plus the selected items.
Owner-scoped space list URLs keep the uploader mid so the resolver can use newer space collection
and series APIs. Without a selector, collection-like inputs select all parsed items; pass
`Selection::Page(index)` for one item, `Selection::Indices(...)` for index lists and ranges, or
`Selection::Latest` for the first parsed item in the upstream list order. Empty collections are
represented as empty item lists, not as missing-field errors.

### Ordinary Video Search

These search APIs are available in the `v0.11.0` source release. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability.

Use `BiliClient::search_videos` with a `VideoSearchQuery` to fetch exactly one bounded page of
ordinary video search metadata. The page contains at most 20 raw rows; the requested page must be
positive, and the upstream page is not truncated by a local page-size setting. `VideoSearchQuery::new`
defaults to page 1 and `VideoSearchOrder::TotalRank`; use `with_page` and `with_order` to choose
otherwise. Each call uses at most two API requests (navigation plus search), each JSON response is
capped at 1 MiB, and requests use the configured timeout. Search uses the configured `api_base` and
both search requests are anonymous; they never receive configured credentials or cookies. After an
explicit selection, normal video hydration follows the existing configured credential profile
rules.

The trimmed keyword must contain 1 to 200 UTF-8 bytes and must not contain control characters;
invalid values are rejected rather than truncated. Before WBI signing and sending, the search
normalization removes ASCII `!`, `'`, `(`, `)`, and `*`, then trims surrounding whitespace again.
If normalization leaves an empty keyword,
the request is rejected.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, Input, Selection, VideoSearchItem, VideoSearchOrder,
    VideoSearchQuery,
};

fn choose_row_from_ui(items: &[VideoSearchItem]) -> Option<usize> {
    let _ = items;
    None // Replace with a UI choice from these exact rows.
}

async fn search_and_plan() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let page = client
        .search_videos(
            VideoSearchQuery::new("Rust async")
                .with_page(2)
                .with_order(VideoSearchOrder::PubDate),
        )
        .await?;

    println!("page {} of {}", page.page, page.total_pages);
    for (index, item) in page.items.iter().enumerate() {
        println!("{}. {} {:?} {:?}", index + 1, item.title, item.bvid, item.aid);
    }

    // Ask the UI about this exact page before resolving or planning a result.
    let selected_index = choose_row_from_ui(&page.items);
    if let Some(selected_index) = selected_index {
        if let Some(item) = page.items.get(selected_index) {
            let input = if let Some(bvid) = &item.bvid {
                Some(Input::Bvid(bvid.clone()))
            } else {
                item.aid.map(Input::Aid)
            };

            if let Some(input) = input {
                let plan = client
                    .plan(input, Some(Selection::Page(1)))
                    .await?;
                println!("planned {} entries", plan.entries.len());
            }
        }
    }

    Ok(())
}
```

The example searches once, passes those exact rows to the UI selection hook, and plans from the
selected item's BVID or aid. Replace `choose_row_from_ui` with the application's UI; it should return
the zero-based offset chosen from the supplied `items` slice or `None` when the user has not chosen.
This direct-ID example pins the displayed ordinary-video identity and retains existing direct-video
resolution behavior; it does not carry search-selection context for PGC detection. PGC auto-detection
runs only when selecting through `Input::VideoSearch`, which performs a fresh query. After that path
confirms a PGC episode, use its planned `epid` as `Input::Episode(epid)` to keep later operations on
the same episode.

`VideoSearchOrder` supports total rank, clicks, publication time, danmaku, favorites, and comments;
the wire values are `totalrank`, `click`, `pubdate`, `dm`, `stow`, and `scores`. `VideoSearchPage`
reports `page`, `page_size`, `total`, `total_pages`, `next_page`, and `items`. `page` uses the
positive page reported by the service, or the requested page when the response omits that field;
`next_page` is derived from the actual `page`. Serialized fields use snake_case. Search items expose
optional BVID, aid, and cid values along with title, author, duration, publication time, counts,
cover URL, and description; absent upstream identifiers stay absent.

For `Input::VideoSearch`, `resolve_input`, `plan`, `plan_download`, and `plan_playback` require an explicit
`Selection::Page`, `Selection::Indices`, or `Selection::All`. Indexes are one-based in the filtered
and deduplicated results from a fresh query; the upstream order can change between calls, so an
index does not pin an earlier displayed snapshot. `All` means only the page fetched by that call. To
plan the exact result selected from a displayed `VideoSearchPage`, use its BVID or aid to construct
`Input::Bvid` or `Input::Aid` and call `plan` directly, as in the example above. The
selected result is hydrated through the ordinary video resolver; collection-style video planning
uses its first video part (P1) for ordinary UGC results. To choose another part, use the selected item's BVID or aid as a
normal video input and select its page there. The dedicated `search_videos` call remains metadata-only. Search
uses `api_base` for `/x/web-interface/nav` and `/x/web-interface/wbi/search/type`, which must be
supported by the selected service; the
PGC Web playurl route does not imply search support. Search results remain ordinary video collection
items; they do not gain a PGC episode field. If a selected BVID or aid's official `view` response
contains a `data.redirect_url` on `bilibili.com` or `www.bilibili.com` matching
`/bangumi/play/ep<ID>`, the resolver requests `/pgc/view/web/season?ep_id=<ID>` through the configured
PGC metadata route (the default uses `pgc_base`; service-only routing requires the `Season` capability).
It accepts the match only if the returned season contains that episode and its aid matches the
selected video. Planning, playback, and download preserve the confirmed episode ID and cid. If an
episode redirect cannot be confirmed, resolution fails explicitly; it does not guess a PGC identity
or interpret an ordinary error as a regional restriction. Confirmed PGC episodes use the existing
configured PGC Web playurl route; Web and APP retain their existing restricted-area proxy fallback.
TV playurl semantics do not change. Search `api_base`, PGC metadata `pgc_base`, and
`PgcWebPlayurlRoute` are separate settings. `PgcMetadataRoute` independently selects the supported
domestic episode/season metadata service described below.
Availability depends on the selected service and the caller's access.

`Input::VideoSearch` and `VideoCollectionKind::Search` add public enum variants. Downstream
exhaustive matches need to handle them; runtime behavior for existing input kinds is unchanged.

### Popular Video Metadata

This API is available in the `v0.11.0` source release. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability.

Call `BiliClient::popular_videos` to fetch one bounded metadata page. The default query is page 1
with 20 rows; page size is limited to 1–20.

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, PopularVideoQuery};

async fn read_popular() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let page = client
        .popular_videos(PopularVideoQuery::new().with_page(2).with_page_size(10))
        .await?;

    println!("requested page {} (size {})", page.requested_page, page.requested_page_size);
    for item in &page.items {
        println!("{} {} {:?}", item.aid, item.title, item.bvid);
    }
    if let Some(next_page) = page.next_page {
        println!("request page {next_page} explicitly");
    }
    Ok(())
}
```

Each call makes one anonymous GET through the configured `api_base` to
`/x/web-interface/popular?pn=<page>&ps=<page-size>`, with a 1 MiB response cap and the configured
request timeout. Redirects are not followed. The request uses only `api_base` and the configured
timeout; it does not inspect credential profiles or run credential preflight, renewal, resolver,
restricted-area, or PGC configuration. Credentials, cookies, and access keys are not loaded or sent.
A configured service must support this endpoint, its query parameters, and the response shape.
API errors use the ordinary `Result` error path; endpoint compatibility does not guarantee request
success.

`PopularVideoPage` exposes the requested page and page size, `has_next`, `next_page`, and `items`.
The upstream response only contains `data.list` and `data.no_more`; it does not return a page or
total count. `no_more` controls continuation, while the page fields preserve the request parameters.
Because the list is dynamic, separate requests do not share a fixed snapshot or guaranteed stable
ordering. The API does not automatically fetch another page.

`PopularVideoItem` exposes positive `aid`, optional `bvid`, `title`, optional `author`,
`author_mid`, `duration_seconds`, `pub_time`, `cover_url`, `description`, `category_name`,
`recommendation_reason`, and `stats`. Optional statistics include view, danmaku, reply, favorite,
coin, share, and like counts. When present, a BVID is format-checked and its decoded aid must match
the row's `aid`; conflicting identifiers reject the response. Missing BVID values are not
synthesized. This API does not hydrate details, resolve playurl, request images or
media, or add a generic `Input` variant. To use a displayed item in an existing flow, explicitly
construct `Input::Bvid` or `Input::Aid`; this uses the existing direct-video behavior and access
rules, without carrying selected-row PGC detection.

### Global Ranking Metadata

This API is available in the `v0.11.0` source release. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability.

Call `BiliClient::ranking_videos` to fetch one bounded global ranking response:

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, RankingVideoOptions};

async fn read_ranking() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let page = client
        .ranking_videos_with_options(RankingVideoOptions {
            max_response_bytes: 2 * 1024 * 1024,
        })
        .await?;

    if let Some(note) = &page.note {
        println!("{note}");
    }
    for item in &page.items {
        println!("{} {} {}", item.rank, item.aid, item.title);
    }
    Ok(())
}
```

Each call uses the configured `EndpointConfig.api_base` and may first make at most one anonymous GET
to `/x/web-interface/nav` for public `wbi_img` keys. Navigation response codes `0` and `-101` are
accepted for key extraction. It then makes one WBI-signed GET to
`/x/web-interface/ranking/v2?rid=0&type=all&web_location=333.934`; the existing signer adds `wts` and
`w_rid`. The ranking category and type are fixed. Each request uses the configured per-request
timeout and does not follow redirects. `RankingVideoOptions.max_response_bytes` sets one byte-cap value applied separately to each response;
each response gets that full cap, and they do not share a combined byte budget. Its default is exposed by
`DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES` (1 MiB). The value must be positive; zero is rejected
before any HTTP request. `ranking_videos()` keeps the 1 MiB default. There is no arbitrary row-count
limit: all valid rows are returned in source order. No navigation-key cache is introduced.

Only the API base, timeout, and response-size option are used; credentials, cookies, and access keys are not loaded or sent.
The operation does not perform credential renewal, device-cookie initialization, ticket requests,
resolver, restricted-area, or PGC initialization. A configured service must support both navigation
and ranking endpoints, their query parameters and response shapes, and forward the signed ranking
query.

`RankingVideoPage` contains an optional `note` and `items`. Each `RankingVideoItem` has one-based
`rank` from its source position, `aid`, optional `bvid`, `title`, optional author and display metadata.
Missing, null, empty, and whitespace-only BVID values remain absent. The item also has a
`RankingVideoStats` value with seven optional counters: view, danmaku, reply, favorite, coin,
share, and like. The ranking has no fixed time period, and source order may change between requests;
there is no snapshot, total, pagination, or category/type configuration guarantee.

This API is metadata only: it does not hydrate details, resolve playurl, request images or media, add
a generic `Input` variant, or add selected-row PGC detection. To target an item through an existing
flow, explicitly construct `Input::Bvid` or `Input::Aid`; ordinary direct-video behavior and access
rules apply.

### Category Video Batch

The `0.11.1` source release adds `BiliClient::category_videos` as a metadata-only, one-request API.
`CategoryVideoQuery::new(rid)` defaults to a batch size
of 20 and a decoded response cap of 1 MiB, exposed as `DEFAULT_CATEGORY_VIDEO_BATCH_SIZE` and
`DEFAULT_CATEGORY_VIDEO_MAX_RESPONSE_BYTES`. The RID, batch size, and byte cap must all be positive.
Use `with_batch_size` and `with_max_response_bytes` to configure them. The endpoint is
`/x/web-interface/newlist` with the requested `rid`, fixed `pn=1`, and `ps` batch size.
`max_response_bytes` limits the decoded body size. `batch_size` supplies the requested `ps` value;
the number of returned rows may differ. There is no arbitrary row-count limit.

```rust,no_run
use bbdown_core::{BiliClient, CategoryVideoQuery, ClientConfig};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let batch = client
        .category_videos(
            CategoryVideoQuery::new(1)
                .with_batch_size(10)
                .with_max_response_bytes(2 * 1024 * 1024),
        )
        .await?;
    println!("{} rows for requested category {} (batch {})", batch.items.len(), batch.requested_rid, batch.requested_batch_size);
    Ok(())
}
```

The call uses only the configured API base and request timeout, sends no credentials, follows no
redirects, and does not initialize PGC metadata or resolver routes. A configured API base must
support the exact endpoint, query, and native `data.archives` response envelope. Every row in a
valid batch is retained in source order within the decoded-byte cap; malformed required fields fail
the batch instead of being silently skipped. The endpoint's sampled `page.count` was zero
with nonempty archives, and sampled `pn=2` did not advance rows, so the API does not expose totals
or continuation. It also does not promise stable order or latest rows. `CategoryVideoBatch` exposes
`requested_rid`, `requested_batch_size`, and `items`. `CategoryVideoItem` maps `category_id`/`category_name`
to `tid`/`tname` and `category_v2_id`/`category_v2_name` to `tidv2`/`tnamev2`; these pairs describe
the returned row independently and are not derived from requested `rid`.
It does not add an `Input`, selection, detail hydration, playurl, or download path. The bundled-menu
snapshot and opt-in remote configuration are documented below; a complete or current-effective
taxonomy, pagination, dynamic channel feeds, and topics remain future work.

### Offline Category Catalog Snapshot

`bbdown_core::category_catalog() -> Result<CategoryCatalog>` reads bundled JSON and makes no network request. It is independent of `BiliClient`, endpoint configuration, credentials, resolvers, and request timeout. The CLI equivalent is `bbdown category catalog [--json]`.

```rust,no_run
use bbdown_core::{category_catalog, Result};

fn read_catalog() -> Result<()> {
    let catalog = category_catalog()?;
    println!("{} top-level menu entries", catalog.entries.len());
    Ok(())
}
```

`CategoryCatalog` carries `scope`, `captured_at`, `source_url`, `source_asset_url`, `source_asset_sha256`, and `entries`. Each recursive `CategoryCatalogEntry` carries `name`, `url`, optional `channel_id`, optional `sub_channel_id`, optional `tid`, and `children`. Keep these identifiers separate: the navigation IDs do not translate to `tid`.

The embedded data is the frontend's `channelList` fallback menu, with 28 roots and 114 nested entries in source order. It preserves 12 entries without `tid`, repeated `tid` values 17 and 138, `tid=246` on two distinct car subentries, and mixed UGC, PGC, and non-video routes; the separate `sideChannelList` is excluded. The fallback may be overridden by a remote key-value menu at runtime, which this API does not fetch. It is not a complete or current taxonomy, has no UGC/PGC discriminator, and does not prove that each `tid` works with the legacy video-list endpoint. `source_url` is `https://www.bilibili.com/c/douga/`; `source_asset_url` is `https://s1.hdslb.com/bfs/static/shanks/channel/assets/index-bedd2c00.js` with `source_asset_sha256=e9a6380a51acb054d8728db716a10a13818371a7834ba5f4f53a4b7872cfcbcb`. `captured_at` is the asset acquisition time (`2026-10-22T22:32:44.646206Z`), not an upstream revision. URLs normalize to HTTPS and drop tracking-only `visit_id` parameters while preserving menu paths, functional query parameters, and functional URL fragments.

The CLI JSON output includes all fields and provenance; human output groups children under parents and shows navigation IDs separately from `tid`. This API does not perform ID translation, generic URL parsing, content enumeration, or video listing. Explicitly pass a known RID to `category list` only when the caller has selected one. The live API below retrieves remote configuration only; a complete or current-effective taxonomy, pagination, dynamic channel feeds, and topics remain future work.

### Live Channel Menu Configuration

`BiliClient::channel_menu(&ChannelMenuOptions) -> Result<ChannelMenu>` retrieves configuration metadata from one anonymous GET to `/x/kv-frontend/namespace/data?appKey=333.1339&nscode=10` through the configured `api_base`, using the configured request timeout and never following redirects. It sends the configured anonymous `User-Agent`, `Accept: application/json`, and fixed `Referer: https://www.bilibili.com/`; it never sends a Cookie or access key. The CLI requires a positive timeout for live mode. It does not load credentials, PGC metadata, resolver, or restricted-area proxy settings. `ChannelMenuOptions` defaults to `DEFAULT_CHANNEL_MENU_MAX_RESPONSE_BYTES` (1 MiB); `with_max_response_bytes(usize)` sets one positive cap, and zero is rejected by `channel_menu` before HTTP. The same cap limits decoded HTTP response bytes and the cumulative encoded bytes of selected records plus the UTF-8 bytes of each materialized root key, charging duplicate key occurrences repeatedly before materialization. There is no arbitrary row-count cap or literal heap-byte guarantee; callers may raise the cap for larger configuration. Source failures are explicit and do not fall back to the bundled offline catalog.

```rust,no_run
use bbdown_core::{BiliClient, ChannelMenuOptions, ClientConfig};

async fn read_live_menu() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let options = ChannelMenuOptions::default()
        .with_max_response_bytes(2 * 1024 * 1024);
    let menu = client.channel_menu(&options).await?;
    println!("{} configured root entries", menu.entries.len());
    Ok(())
}
```

The response has `scope=remote_channel_menu_config`, optional opaque `version_id` and `app_version_id`, and source-ordered `entries`. The endpoint's `data.data` object contains flattened `channel_list.*` keys whose values are JSON strings; the parsed `sort` array defines the exposed order. A missing or malformed required sort value or referenced record is an explicit error. A recursive `ChannelMenuEntry` contains optional root KV `key`, `name`, `url`, `route`, optional `channel_id`, `sub_channel_id`, `tid`, `season_type`, raw numeric `enable_sub`, and `children`. Root keys are independent of routes and numeric IDs; children have no root key. Explicit zero TIDs, duplicate entries, and configured child entries with `enable_sub=0` are retained. Empty URLs are valid data; protocol-relative URLs normalize to HTTPS while query strings and functional URL fragments are retained. Empty configured arrays return a successful zero-entry menu.

The endpoint returns remote configuration, not the website's effective or visible menu. The website may apply runtime selection, side-menu groups, or unsorted configuration that this API does not resolve. It does not imply a TID/RID mapping, infer UGC or PGC types, enumerate content, create feeds or pages, hydrate entries, or access playurl/media. The existing offline `category_catalog()` command/API is unchanged and remains separate.

### PGC Timetable Metadata

This API is available in the `v0.11.0` source release. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability.

Call `BiliClient::pgc_timetable` to fetch one upstream timetable response for
`PgcTimetableKind::Anime` or `PgcTimetableKind::Guochuang`:

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, PgcTimetableKind};

async fn read_timetable() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let timetable = client.pgc_timetable(PgcTimetableKind::Anime).await?;

    for day in &timetable.days {
        println!("{} (weekday {})", day.date, day.day_of_week);
        for episode in &day.episodes {
            println!("{} {}", episode.pub_time, episode.title);
        }
    }
    Ok(())
}
```

The method makes one anonymous request through the configured `pgc_base` to
`/pgc/web/timeline/v2`, using only the matching `season_type` value (`1` for anime, `4` for Chinese
animation). The response is capped at 1 MiB, 32 day groups, and 4096 aggregate raw rows; limits reject
the response instead of silently truncating it. Redirects are not followed. A compatible configured
service must support this endpoint and response shape. `PgcWebPlayurlRoute` applies only to PGC Web
playurl requests. Configured credentials and cookies are not sent.

When `PgcMetadataRoute::ServiceOnly` is selected, timetable requests use the caller-selected service
only when it declares `PgcMetadataCapability::Timetable`. The capability is checked before HTTP;
`Season` and `MediaReview` do not imply timetable support. The service receives the same endpoint and
query, anonymously, without redirects or fallback. Its decoded response limit is the smaller of the
service limit (8 MiB by default, or the configured `with_max_response_bytes` value) and the timetable
1 MiB limit.

`PgcTimetable` exposes `kind`, `latest`, and `days`. Days retain service order, empty groups, and the
upstream `date`, `date_ts`, `day_of_week`, and `is_today` fields. Episodes retain their optional
positive `episode_id`, positive `season_id`, `title`, `pub_index`, `pub_time`, `pub_ts`, `published`,
`delayed`, optional `delay_index`, optional `delay_reason`, and optional `cover_url` fields. `latest`
remains a separate upstream block without inferred freshness semantics. Date and publication-time
strings are service labels; this API does not convert them to the local timezone. The endpoint returns
a server-defined window without a date-range or pagination option.

This is a metadata-only API, not an `Input` variant or a collection download path. A present
`episode_id` can be used as `Input::Episode(id)` for existing metadata, planning, playback, or download
operations, subject to their normal access requirements. Rows without an episode ID retain their
season ID but do not gain a synthesized episode ID. A false `published` value does not imply
playability. Movie and TV category-index metadata is available through the separate APIs below.

### PGC Movie and TV Index Metadata

These APIs are available in the `v0.11.0` source release. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability.

Use `BiliClient::pgc_index(PgcIndexQuery)` to fetch one movie or TV metadata page, and
`BiliClient::pgc_index_conditions(PgcIndexKind)` to fetch that category's filter and order choices.
`PgcIndexQuery::new(kind)` selects the category and defaults to page 1, page size 20, and descending
play order. Use `with_page`, `with_page_size`, `with_order`, `with_sort`, and `with_filters` to
configure a query.
Movie ordering supports play, updated, release date, and score; TV supports play, updated, danmaku,
follow, and score. Score is descending-only. Page size is 1–20. Each query is validated before a
request; filter strings must be non-empty, contain no control characters, and be at most 256 UTF-8
bytes. The conditions response is bounded to 32 filter groups, 4096 aggregate values, and 64 order
choices.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, PgcIndexFilterSelection, PgcIndexKind, PgcIndexOrder,
    PgcIndexQuery, PgcIndexSort,
};

async fn list_movies() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let conditions = client.pgc_index_conditions(PgcIndexKind::Movie).await?;
    let area_keyword = conditions
        .filters
        .iter()
        .find(|filter| filter.field == "area")
        .and_then(|filter| filter.values.first())
        .map(|value| value.keyword.clone());
    let query = PgcIndexQuery::new(PgcIndexKind::Movie)
        .with_page(1)
        .with_page_size(20)
        .with_order(PgcIndexOrder::Play)
        .with_sort(PgcIndexSort::Descending)
        .with_filters(PgcIndexFilterSelection {
            area: area_keyword,
            ..PgcIndexFilterSelection::default()
        });
    let page = client.pgc_index(query).await?;
    println!("page {} of {}", page.page, page.total);
    if let Some(next_page) = page.next_page {
        println!("next page: {next_page}");
    }
    Ok(())
}
```

Conditions preserve the source order and opaque `field`, `keyword`, and display `name` strings.
Use the `keyword` returned for the specific category as the matching selection value. Do not infer
cross-category IDs or parse release-date values as years; the upstream value can be an interval.
Listing fetches only the requested result page and does not fetch conditions, automatically paginate,
resolve season details, or download media. `PgcIndexPage` reports the actual page and page size from
the service, `total`, `has_next`, the `next_page` derived from the actual page when more results
exist, and its items. Use `next_page` for an explicit later call. `PgcIndexItem` exposes the positive
`season_id`, optional `media_id` and `first_episode_id`, title, and optional subtitle, cover,
`index_show`, finished state, score, order text, and season status. `first_episode_id` is the first
upstream episode, not the latest one; absent IDs are not synthesized.

Each API call makes one anonymous request through configured `pgc_base` to the corresponding
`/pgc/season/index/result` or `/pgc/season/index/condition` endpoint. The service must support that
endpoint and response shape. Requests do not load credential profiles or send configured credentials
or cookies, do not follow redirects, use the configured timeout, and cap JSON responses at 1 MiB.
`PgcWebPlayurlRoute` covers PGC Web playurl only; index metadata uses the configured PGC base unless
the caller explicitly selects `PgcMetadataRoute::ServiceOnly` with `Index`. The listing is
metadata only: an `ss<ID>` or `md<ID>` must still go through existing season resolution with an
explicit selection; `latest` keeps its main-episode meaning. An available exact episode ID can use
existing `ep<ID>` flows. No generic input, automatic hydration, or download path is added.

When `PgcMetadataRoute::ServiceOnly` is selected, both index APIs use the caller-selected service
only when it declares the independent `PgcMetadataCapability::Index` capability. This covers both
`/pgc/season/index/result` and `/pgc/season/index/condition` for movie and TV categories. Result
requests preserve type, season type, order, sort, page, page size, and optional filter parameters;
condition requests preserve type and season type. The default `Configured` route remains unchanged.
Service-only requests are anonymous, do not follow redirects, and never fall back to `pgc_base` or a
proxy. Their decoded response cap is the smaller of the service limit (8 MiB by default, or
`with_max_response_bytes`) and the index's existing 1 MiB limit.

### Capability-Declared PGC Metadata Service

`PgcMetadataRoute` independently routes domestic PGC episode/season hydration, media-review,
timetable, and movie/TV index metadata. Its default `Configured` variant preserves the existing
`EndpointConfig::pgc_base` route.
Use `ServiceOnly(service)` when the caller has selected a compatible local or private service and
knows which exact endpoint capabilities it supports:

| Capability | Endpoint | Lookup scope |
| --- | --- | --- |
| `PgcMetadataCapability::Season` | `/pgc/view/web/season` | Domestic `ep<ID>` and `ss<ID>` resolution, plus the season step for `md<ID>` |
| `PgcMetadataCapability::MediaReview` | `/pgc/review/user` | The media-review step for domestic `md<ID>` resolution |
| `PgcMetadataCapability::Timetable` | `/pgc/web/timeline/v2` | Anime and Chinese-animation timetable metadata |
| `PgcMetadataCapability::Index` | `/pgc/season/index/result`, `/pgc/season/index/condition` | Movie/TV pages and filter/order metadata |

Index services must preserve the endpoints' native `data` response envelope. The Season,
MediaReview, and Timetable routes use their existing `result` envelope; each route parses only its
selected envelope and ignores unrelated payload fields.

Declare at least one capability. An `ep<ID>` or `ss<ID>` lookup requires `Season`. An `md<ID>` lookup
requires both `Season` and `MediaReview`; the client checks both before sending its first request.
`BiliClient::pgc_timetable` requires `Timetable`; `pgc_index` and `pgc_index_conditions` require
`Index`. Capabilities are independent: `Season` and `MediaReview` do not declare either listing
capability, and `Timetable` and `Index` do not imply one another. If a required capability was not declared, the call fails with an endpoint-specific
capability error before HTTP. Service-only routing never falls back to `pgc_base`, the official
service, a restricted-area proxy, or another endpoint.
`PgcWebPlayurlRoute` remains limited to Web playurl requests.
For compatible service payloads, this changes only the metadata endpoint route; existing parsing,
episode ordering, grouping, and `Latest` selection semantics are preserved.

This route does not cover ordinary-video search, PUGV, international PGC, playurl, or media. Those
continue using their existing endpoint configuration and behavior. A
configured base URL alone does not establish that a service supports these routes or their response
shapes; select a service that actually implements each declared capability. The crate requires an
absolute HTTP(S) base URL with a host and no userinfo, query, or fragment. It does not provide or
verify a compatible public service.

The service sends anonymous requests: it does not forward configured cookies, access keys, or other
credentials, does not follow redirects, and does not invoke proxy fallback. Endpoint paths are
appended to the validated HTTP(S) base URL, preserving its path prefix. Each decoded response body
is independently bounded to 8 MiB by default; the `md<ID>` review and season responses each receive
that full per-response limit. Timetable and index responses use the smaller of this service limit
and their existing 1 MiB limits. `with_max_response_bytes` accepts only a positive byte limit.

The CLI live harness includes anonymous `info` cases for episode, season, and media inputs in
`live-e2e.pgc-metadata.samples.example.json`. This fixture demonstrates the required capabilities and
season/group expectations through the CLI and core routing. It does not cover a separate embedding
application integration, playurl, or media access.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, PgcMetadataCapability, PgcMetadataRoute, PgcMetadataService,
    Selection,
};

async fn resolve_with_private_service() -> bbdown_core::Result<()> {
    let service = PgcMetadataService::new(
        "https://metadata-gateway.example",
        [PgcMetadataCapability::Season, PgcMetadataCapability::MediaReview],
    )?
    .with_max_response_bytes(4 * 1024 * 1024)?;
    let config = ClientConfig::default()
        .with_pgc_metadata_route(PgcMetadataRoute::ServiceOnly(service));
    let client = BiliClient::new(config);
    let resolved = client
        .resolve_input("md22718131", Some(Selection::Latest))
        .await?;
    println!("{resolved:?}");
    Ok(())
}
```

For the CLI, `--pgc-metadata-service-base` and
`--pgc-metadata-service-capabilities` must be supplied together. Capability values are
comma-separated `season`, `media-review`, `timetable`, and `index`; `--pgc-metadata-service-max-response-bytes` is optional,
must be positive, and requires the service pair:

```bash
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities season,media-review \
  --pgc-metadata-service-max-response-bytes 4194304 info md22718131 --json

bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type anime --json

bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index list --type movie --page 1 --page-size 2 --order play --json
```

The older `--pgc-base` / `BBDOWN_PGC_BASE` setting remains available for configured metadata routing.
The new CLI pair explicitly selects service-only routing for the supported capabilities.

### Bounded Dynamic Metadata Pages

Use `BiliClient::resolve_metadata_page(input, options)` for an explicit candidate window from
`Input::FollowingFeed` or `Input::SpaceDynamic(mid)`. Other input kinds are rejected before any
request. Existing `resolve`/`resolve_input` and CLI information queries keep their full collection
semantics; `Selection::Page(n)` continues to select the nth result item.

`MetadataPageOptions` supplies three independent, non-zero per-call budgets:

| Option | Default | Maximum | What consumes it |
| --- | ---: | ---: | --- |
| `max_items` | 100 | 4096 | Valid, unique `(aid, cid)` video pages returned |
| `max_source_items` | 100 | 4096 | Examined dynamic records, including invalid, non-video, and duplicate records |
| `max_requests` | 10 | 512 | Attempted device-cookie initialization, nav, feed, and video-view API calls, including failed attempts |

The operation stops before starting another request once its request budget is exhausted. This
initializer applies only when a non-empty Web cookie is configured. An anonymous Space feed skips
SPI; its first new feed still needs nav and feed. For a non-empty configured cookie, when a new
`SpaceDynamic` feed request is needed and either `buvid3` or `buvid4` value is missing, empty, or
whitespace-only with no matching in-memory initializer result cached, the client makes an
anonymous request to the configured API base's `/x/frontend/finger/spi` endpoint.
It validates the server-issued `data.b_3` and `data.b_4` values. The temporary Space feed Cookie
header removes empty or whitespace-only device-cookie pairs and appends the server value for each
name that has no non-empty configured value. Existing non-empty values are preserved. If each name
already has a non-empty value, an empty duplicate is removed from the temporary header without an
SPI request. This does not modify the original configured cookie or `Credentials`. Validated
server values are cached in client memory shared by clones, keyed by a private digest of the
original cookie, API base, and user agent; no local values are generated. They are never written to
the credential store. `FollowingFeed` and other inputs do not use this initializer. If
initialization fails, the error is returned and no feed request is sent.

The initializer counts toward `max_requests`, as do nav, feed, and video-view calls. A WBI key is
loaded at most once per `resolve_metadata_page` call and reused by later Space feed requests in
that same call. The cursor does not store the key, so the first new Space feed in every call needs
one nav request and one feed request. If a non-empty configured cookie has a missing, empty, or
whitespace-only device value and the initializer cache is cold, that first feed also needs one SPI
request: the group costs three requests. With fewer than three slots, a cold first feed returns
`RequestLimit` without contacting SPI, nav, or feed. If initialization is already cached (or both
names have configured non-empty values), the first new feed in the call costs two requests for nav
and feed. Later feeds in the same call cost one request each because the call-local WBI key and
successful initialization are already available.
If the call has fewer than the required slots, it returns `RequestLimit` before starting that
request group.
Buffered items and pending video-view calls do not need initialization, nav, or feed until another
Space feed is required. Following feeds do not require the WBI lookup. Video-view lookup supplies
cid and expands multi-page videos.
The operation only fetches metadata, with redirects disabled; it does not request tags, playurl,
or media. The request counter counts API attempts, not transport handshakes or protocol
retransmissions. Each response has a 1 MiB JSON byte ceiling, enforced while reading the body.
The same missing-cookie initialization applies to the existing full SpaceDynamic resolver before
its WBI nav request; Following and unrelated paths keep their existing behavior.

`MetadataPage` contains collection information without an unbounded `items` field, a bounded
`items` list, `requests_used`, `source_items_examined`, `stop_reason`, and `next_cursor`.
`MetadataStopReason` distinguishes `ItemLimit`, `SourceItemLimit`, `RequestLimit`, and `End`.
An empty page with a continuation can be a budget stop; it does not mean the source is exhausted.

```rust,no_run
use std::num::NonZeroUsize;
use bbdown_core::{BiliClient, ClientConfig, Input, MetadataPageOptions};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let input = Input::SpaceDynamic(441_167_301);
    let first = client.resolve_metadata_page(input.clone(), MetadataPageOptions {
        max_items: NonZeroUsize::MIN,
        ..Default::default()
    }).await?;
    println!("{} items, {} requests", first.items.len(), first.requests_used);

    if let Some(cursor) = first.next_cursor {
        let next = client.resolve_metadata_page(input, MetadataPageOptions {
            max_items: NonZeroUsize::MIN,
            cursor: Some(cursor),
            ..Default::default()
        }).await?;
        println!("{} next items", next.items.len());
    }
    Ok(())
}
```

`MetadataCursor` is an opaque, cloneable in-memory continuation. It retains unconsumed records
and video pages, so a static fixture can continue without losing the remainder of a batch or
re-fetching already buffered pages. It is bound to the input, normalized API endpoint, and a
private cookie-context digest; switching the source or authentication context is rejected before
network access. It contains no raw credentials, WBI keys, or signed URLs, has redacted debug
output, and is not a serialized persistence format. Each continuation call gets fresh budgets;
callers should also bound the number of calls used for their overall candidate window. Buffered
records and pending video-view calls are consumed without device-cookie initialization, nav, or
feed when no new Space feed request is needed. If a continuation needs a new Space feed, it must
fetch nav again because the cursor does not retain WBI keys; that call then reuses its key for any
later feeds. Its first feed costs nav plus feed, and also SPI if device initialization is still cold.
With a client whose initialization cache is warm (or a cookie that already had non-empty values for
both device names), that group costs two slots. A cold group costs three and preflights all three
before contacting SPI, nav, or feed. Subsequent feeds in that same call cost one slot each. A view
request resumed from buffered cursor state needs only its own request budget and does not repeat nav
or feed.

Upstream dynamic feeds provide no stable snapshot token, so `MetadataConsistency::BestEffort`
is explicit: source changes can cause omissions or reordered results. Repeated, cyclic, or
missing continuation offsets are errors rather than unbounded retries. Fixed response and
cursor-state ceilings also fail explicitly instead of silently dropping records: at most 4096
buffered source records, 4096 expanded video pages, 4096 remembered item identities, and 128
provider offsets.
Expanded pages are produced lazily from one buffered video-detail model. The total UTF-8 string
payload of returned items is capped at 4 MiB; exceeding it is an error rather than truncation.

```mermaid
flowchart TD
    A[Validate input and cursor] --> B[Consume buffered records and pages]
    B --> C{Need upstream metadata?}
    C -->|Yes| D{Next source call needs a Space feed?}
    D -->|No| E{Can reserve the required Following feed or view request?}
    E -->|Yes| F[Fetch Following feed or video view]
    E -->|No| J[Return RequestLimit before the next request]
    D -->|Yes| G{Can reserve needed SPI, nav if not loaded this call, and feed?}
    G -->|Yes| H[Fetch SPI if needed; fetch nav if needed; then feed]
    G -->|No| J
    F --> I[Read bounded JSON and filter records]
    H --> I
    I --> B
    C -->|Limit or source end| K[Return items, usage, stop reason, and cursor]
```

This API was introduced in `bbdown-core` `0.10.0`; version `0.9.0` does not include it. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability, or use a matching source
checkout or local path dependency.
An authenticated actual-core end-to-end check used the original stored cookie and automatic
initialization. Its initial three-request call stopped before video details; a two-request
continuation returned two video metadata items, with five requests and three examined source
records in total. The continuation consumed buffered source records and fetched their video views;
it did not need a new feed, so it did not repeat nav. This validates metadata initialization,
accounting, and continuation; full V2 consumer planning and playback still require separate
acceptance.

Recommendation input uses the web homepage recommendation endpoint. It accepts the
`recommendations`, `recommendation`, and `recommend` shorthands plus the Bilibili homepage URL. The
current implementation emits normal-video `av` cards; non-video recommendation cards are skipped,
and explicit index selection may walk additional `fresh_idx` refresh batches within a safety cap to
cover the filtered video cards.

Per-video related recommendations accept `related:<video>` in `resolve_input`, where `<video>` can
be a numeric aid, `av`/`BV` id, or official desktop/mobile Bilibili video URL, including
`https://m.bilibili.com/video/...`. The typed input is
`Input::RelatedRecommendations(aid)`, and `BiliClient::resolve_related_recommendations(aid,
selection)` provides a direct API returning `VideoCollectionResolution`. The related endpoint returns
one finite batch: it does not paginate, recursively request related videos, or fetch source metadata.
The resolver preserves upstream order, removes the source, invalid records, and OGV records, and
deduplicates by aid. Default/`Selection::All` returns the complete batch, `Selection::Latest` selects
the first result, and page/index/range selections use 1-based indexes within this returned list. An
empty default/all result is a valid empty collection. `Current` and `Episode` selections are rejected
before the endpoint request. The call uses the ordinary web API client configuration and may send its
configured cookie; anonymous requests may be restricted by the upstream service. API errors are
returned through the normal `Result` error path. No additional client configuration is required.
This feature was introduced in `bbdown-core` `0.10.0`; version `0.9.0` does not include it. Check
[crates.io](https://crates.io/crates/bbdown-core) for package availability, or use a matching source
checkout or local path dependency.

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, Input, ResolvedContent, Selection};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let input = Input::RelatedRecommendations(170_001);
    let resolved = client.resolve(input, Some(Selection::Latest)).await?;
    if let ResolvedContent::Collection(recommendations) = resolved {
        println!("{} related videos", recommendations.collection.items.len());
        println!("selected: {}", recommendations.selected_items.len());
    }

    let _all = client.resolve_related_recommendations(170_001, None).await?;
    Ok(())
}
```

History input uses the web history cursor endpoint and therefore requires a cookie on
`ClientConfig::credentials`. The current history collection emits normal-video `archive` records
that can be mapped back to the normal video planning path; other history business types such as
PGC, live, or article records are skipped until those item shapes have dedicated collection planning
support.

Watch-later input uses the web toview endpoint and also requires a cookie on
`ClientConfig::credentials`. It accepts `watchlater`, `watch-later`, `watch_later`, `later`,
`toview`, `https://www.bilibili.com/watchlater`, and `https://www.bilibili.com/list/watchlater`,
then emits normal videos from the authenticated account's watch-later list.

Following input uses the web dynamic feed endpoint and therefore also requires a cookie on
`ClientConfig::credentials`. It accepts the `following` shorthand plus the dynamic home URLs.
Space dynamic input accepts `https://space.bilibili.com/<mid>/dynamic`. Dynamic feed inputs
currently emit normal-video archive cards and skip non-video cards.

The current collection inputs keep their existing `ResolvedContent::Collection` JSON and Rust
surface. Internally they now use the shared feed/list selection layer, so embedders can use the same
index, range, latest, and empty-list semantics across favorites, space uploads, collections, series,
homepage recommendations, history, watch-later, following feeds, and space dynamic feeds.

Normal videos expose an explicit membership query through
`BiliClient::resolve_video_collection_membership("BV...")`. It returns an
`UgcCollectionReference` for a collection or series, or `None` when the video has no `ugc_season`.
This query does not change normal `Input::Bvid` resolution or download planning. Pass the reference
to `BiliClient::resolve_video_collection` to use the existing paginated owner-scoped collection
resolver and obtain a `VideoCollectionResolution`; the resolver uses the space collection/series
endpoints rather than the embedded episode list in the video detail response. A B23 short link must
be expanded to its final BV before calling this API.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, IndexSelection, IndexSelector, ResolvedContent, Selection,
};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let selection = Selection::Indices(IndexSelection::new([
        IndexSelector::index(1),
        IndexSelector::range(3, 5),
    ])?);
    let resolved = client
        .resolve_input("fav456", Some(selection))
        .await?;

    if let ResolvedContent::Collection(collection) = resolved {
        println!(
            "{} selected from {}",
            collection.selected_items.len(),
            collection.collection.title
        );
    }

    Ok(())
}
```

The same index selection type applies to normal video pages and season episode indexes. The CLI
parser accepts equivalent strings such as `1`, `page:1`, `1,3-5`, and `page:2-4,7`.
`Selection::Episode(epid)` remains an exact PGC episode-id selector.

Domestic PGC `SeasonMetadata` exposes ordered `episode_groups`. `kind` is `Main` or `Section`;
`source_id` is an optional upstream ID normalized to a string, and `title` is an optional upstream
title. Main-group ID and title come from the upstream `positive` object when provided; section
metadata comes from its corresponding `section` entry. `episode_positions` contains zero-based
indexes into `SeasonMetadata.episodes`; positions
are not episode IDs or display indexes. Preserve group order, including empty sections and duplicate
titles, and use `.get(position)` so sparse or future metadata cannot panic. Groups remain available
on the full metadata result even when a selection resolves only some episodes. Intl and PUGV seasons
retain their flat behavior.

```rust
use bbdown_core::SeasonMetadata;

fn print_episode_groups(season: &SeasonMetadata) {
    for group in &season.episode_groups {
        let name = group.title.as_deref().unwrap_or("(untitled)");
        println!("{:?}: {name}", group.kind);
        for &position in &group.episode_positions {
            if let Some(episode) = season.episodes.get(position) {
                println!("  position {position} (episode {}): {}", episode.index, episode.title);
            }
        }
    }
}
```

Legacy serialized JSON without `episode_groups` deserializes to an empty list. Rust callers that
construct `SeasonMetadata` with a struct literal must provide the new field; prefer consuming the
metadata returned by the API over constructing output models.

PGC season and review metadata use the configured PGC base for `/pgc/view/web/season` and
`/pgc/review/user` unless the caller explicitly selects the capability-declared service-only route
above. `PgcWebPlayurlRoute` applies only to Web playurl requests and does not route metadata. The
crate provides no public gateway or automatic metadata fallback.

Download planning maps selected collection items back to normal video entries, so downstream
download execution, archive duplicate checks, stream selection, cover, subtitles, and danmaku
sidecars use the same APIs as normal video downloads. Planning may fetch only the selected batch item
set because `DownloadPlan` does not expose collection metadata. PUGV/cheese episode inputs resolve
as seasons, follow paginated episode lists when the API reports additional pages, and plan through
`StreamSource::PugvWeb`.

## Credentials

Embedding projects can either use `CredentialStore` or inject credentials from their own storage.
Do not log raw credential values. `Credentials` debug output is redacted, but application logs should
still treat credentials as secrets.
The default `CredentialStore::load()` and `CredentialStore::save()` methods preserve the legacy
single-profile JSON file shape. Use `CredentialProfiles` plus the `load_profiles`/`save_profiles`
and `load_profile`/`save_profile` helpers when an embedding project needs multiple accounts. A legacy
flat file loaded through the profile API appears as the `default` profile, and saving a named profile
migrates the store to the versioned profile document without dropping the default credentials.
`CredentialProfileSelection` and the selected-profile store helpers provide the same default-profile
versus named-profile routing used by the CLI, so embedders can bind user-selected accounts without
duplicating the migration behavior.
Use `CredentialStore::set_default_profile(profile)` when an application wants a persistent account
switch; it accepts an existing profile or the current default profile as a no-op. Keep using
`CredentialProfileSelection::named(profile)` for a one-request override.
For incremental updates, prefer `CredentialStore::update_profile`,
`CredentialStore::update_selected_profile`, or `CredentialStore::update_profiles` over a separate
`load_profiles` then `save_profiles` round trip. These helpers take a cooperative per-store lock,
reload the latest on-disk profile document, apply only the requested mutation, and then write the
private file back, so unrelated profiles and provider refresh secrets are not overwritten by a stale
snapshot from another `bbdown` process. Stale lock files whose owner process can be confirmed gone,
plus older lock files without owner-pid metadata, are reclaimed after a short recovery window;
still-running or unverifiable owners are not reclaimed. Lock acquisition and stale reclaim are
serialized by the same companion guard. Writes check that their lock token is still current after the temporary file is written and
immediately before replacing the credential file, and lock release checks the same token before
deletion. The CLI's automatic access-key refresh path also validates
that the current selected profile name still matches the request profile, and that the profile still
matches the request's old access key, access-key provider metadata, refresh token, refresh provider,
and keypair before saving a refresh response; if not, it leaves the current store untouched.
Profile documents can also carry optional lifecycle metadata through `CredentialProfileMetadata` and
`CredentialLifecycleMetadata`. This metadata records provenance, checked-at/expiry timestamps, and
whether a refresh token was present without storing raw refresh-token values in the metadata map.
Legacy flat stores keep the old shape, empty metadata is omitted from serialized profile documents,
unknown or malformed optional metadata is ignored on load, and automatic refresh remains a separate
policy layer.
When an embedding server must bind login or renewal to the same account, call
`BiliClient::credential_account_identity(CredentialKind::Cookie)` or the corresponding
`AccessKey`/`TvAccessKey` kind. A successful result contains the credential kind and a verified,
positive `account_id` from the official Web or signed OAuth endpoint. Unlike a health check,
logged-out, missing, malformed, or rejected identities are errors; a successful health probe alone
does not establish identity. The response body is bounded to 64 KiB, OAuth probes do not forward
the Web cookie, and debug/error output does not include credentials or account IDs. Keep the returned
identity on the server and compare it before replacing a profile; the library does not grant callback
authority or perform credential storage on the caller's behalf.
For a generic access key whose signing issuer is known, call
`BiliClient::access_key_account_identity_with_keypair(AccessKeyIdentityKeypair::Android)` and select
the actual `IntlBstar`, `BiliTv`, `Android`, or `AndroidB` keypair. This method makes one probe with
that keypair and reads only `Credentials::access_key`, even when the selected keypair is `BiliTv`.
BiliTv signing uses `EndpointConfig::tv_passport_poll_base`, including when a legacy probe falls
back to that keypair. If that TV base remains at its default while only `passport_base` is
overridden, it uses the main override, matching existing BiliTv refresh routing. Other generic
keypairs use `passport_base`. A BiliTv probe does not fail over to another base; the legacy method
may continue to a different keypair only for the rejection codes documented below.
The default generic identity method supports legacy keys without issuer metadata: it tries these
four keypairs in that order only after API codes `-663` or `-3`, within one aggregate
`ClientConfig::request_timeout` budget. Other API rejections, transport failures, oversized or
malformed responses, and missing or nonpositive account IDs stop immediately. Provider names and
refresh-keypair metadata alone do not prove the issuer of a currently stored key. Cookie and TV
identity probes retain their separate credentials and existing request paths; health checks are
unchanged.
These additive APIs were introduced in the published `0.8.0` release and are unavailable in the `0.7.0` crate.
For QR login, convert `QrLoginTicket` to `QrLoginTicketOutput` when a downstream application needs a
stable serialized scan URL and `qr_payload`; current WEB and TV login flows use the scan URL itself
as the QR payload. The compatibility `poll_web_qr_login` / `poll_tv_qr_login` methods return
`QrLoginState::Succeeded { credentials: Credentials }`. Call
`poll_web_qr_login_credentials` / `poll_tv_qr_login_credentials` when storage needs
`QrLoginCredentials`, which contains the runtime `Credentials` plus optional refresh metadata.
Embedders that own storage should persist the runtime credential separately from the refresh token:
store WEB refresh tokens with
`CredentialProfileSecrets::set_cookie(CredentialRefreshSecret::default().with_refresh_token(...))`
and TV refresh tokens with `set_tv_access_key(...)`, while lifecycle metadata records only
`refresh_token_present` and any expiry derived from `expires_in`.
For generic access-key authorization, `AccessKeyLoginConfig::biliplus(callback_origin)` builds a
BiliPlus/BALH-compatible browser handoff URL whose `AccessKeyLoginTicketOutput::qr_payload` can be
rendered directly as a QR code. The parser accepts the historical `balh-login-credentials:` message
shape with either a JSON payload or URL/query callback, returning `AccessKeyLoginCredentials` with the
generic `access_key` plus optional refresh/expiration metadata. Calling `credentials()` converts only
the generic access key into the existing `Credentials` model, so embedding applications that own
storage should persist lifecycle metadata from `oauth_expires_at`, `expires_at`, `expires_in`, and
`refresh_token` explicitly. Refresh secrets should be kept separate from runtime `Credentials`:
use `CredentialProfileSecrets` with an `AccessKeyProviderSecret` under the provider that produced the
current access key. The CLI writes BiliPlus/BALH callbacks under the `balh_biliplus` provider and
marks their refresh provider as `bilibili_main_oauth2` with the `bili_tv` keypair family. The CLI
login path records lifecycle metadata in the selected credential profile: absolute expiry fields are
stored directly, relative `expires_in` values are converted from the acquisition time, and
refresh-token presence is stored without copying the token value into lifecycle metadata. In browser
`postMessage` flows, prefer
`AccessKeyLoginTicketOutput::credentials_from_message(event_origin, data)` so the sender origin is
validated against the ticket's trusted auth or callback origin before parsing. Use the raw
`AccessKeyLoginCredentials::from_balh_*` parsers only after an embedding application has already
validated message provenance.
For access-key lifecycle orchestration, evaluate
`AccessKeyRenewalDecision::from_profile_status(profile_status, force_reauthorization)` after loading
`CredentialProfiles::profile_lifecycle_status(...)`. A `NoAction` decision means the selected
profile's access-key metadata is still fresh under the caller's policy; `Reauthorize` means the UI
should either try provider-specific refresh or render a new `AccessKeyLoginTicketOutput` and collect
another BALH callback. The decision's `automatic_refresh_readiness` field is intentionally explicit:
`metadata_only_refresh_token` means a previous callback reported a refresh token before provider
secrets were stored; `ready` means the selected profile has a provider-scoped refresh secret,
refresh provider, and any provider keypair required for network refresh.
Build an `AccessKeyRefreshRequest` from the saved access key plus the matching
`AccessKeyProviderSecret`, then call `BiliClient::refresh_access_key(...)`. The client supports
Bilibili main OAuth2 refresh through `EndpointConfig::passport_base` and BiliIntl OAuth2 refresh
through `EndpointConfig::intl_passport_base`; `bili_tv` main-provider keypairs are routed to the TV
OAuth refresh path. It returns a fresh `AccessKeyLoginCredentials` value so callers can reuse the same
lifecycle/secret persistence path as initial access-key login. Treat
network or API refresh failures as non-destructive: keep the old credential and fall back to
reauthorization UI when policy requires user action.
WEB cookie and TV-token refresh are exposed as separate primitives because they are not
provider-scoped generic access keys. Build `WebCookieRefreshRequest` from the saved cookie plus its
saved refresh token, then call `BiliClient::refresh_web_cookie(...)`; the client checks
`/x/passport-login/web/cookie/info`, derives the RSA-OAEP/SHA-256
`correspond/1/{path}` challenge, extracts
`refresh_csrf` from `EndpointConfig::web_base`, calls the cookie refresh endpoint, merges
`Set-Cookie` headers, and confirms the old refresh token. The returned
`WebCookieRefreshCredentials::refreshed` flag is `false` when Bilibili says the existing cookie does
not need refresh; embedders should treat that as a no-op rather than rewriting credentials or
acquisition metadata, though recording a fresh checked timestamp is useful for later preflight
decisions. Build `TvAccessKeyRefreshRequest` from
the saved TV token plus its refresh token, then call `BiliClient::refresh_tv_access_key(...)`; this
routes through the TV OAuth refresh endpoint using `EndpointConfig::tv_passport_poll_base` and
returns `TvAccessKeyLoginCredentials` with a runtime `tv_access_key`, optional refresh token, and
expiry metadata when a TV passport override is configured; otherwise it keeps the main
`EndpointConfig::passport_base` for compatibility with existing main OAuth refresh deployments.
These refresh calls do not mutate storage; embedders should save the returned credential, lifecycle
metadata, and `CredentialRefreshSecret` only after confirming the request still matches the selected
account.
Call `BiliClient::check_credential_health()` when an embedding project needs a redacted diagnostic
report before deciding whether to prompt for login, import a token, or continue with anonymous
requests. The report includes one probe each for the WEB cookie, generic `access_key`, and TV
`tv_access_key`; `kind` identifies the credential slot and `scope` identifies the checked consumer.
The generic `access_key` probe currently covers the intl/Bstar OAuth-info scope only, so downstream
applications that need APP gRPC or proxy-specific assurance should treat that as a separate policy
decision. Probe messages are sanitized before they are serialized. Use `CredentialHealthReport::summary()`
for a compact, JSON-friendly aggregate status and `CredentialHealthReport::probe(kind, scope)` when
UI or preflight policy needs one exact probe.
Profile documents can also be evaluated without network I/O through
`CredentialProfiles::profile_lifecycle_status(profile, policy)` or
`CredentialProfiles::lifecycle_statuses(policy)`. `CredentialLifecyclePolicy` requires an explicit
`now_unix_millis` value so embedders can make deterministic stale/expiring decisions in UI,
background jobs, or tests.
For plan/download preflight, build a `CredentialPreflightReport` from the selected profile lifecycle
status and the media request context. `CredentialPreflightReport::from_client_context(...)` is the
conservative client-config form, while `CredentialPreflightReport::from_media_request_context(...)`
lets embedders skip restricted-area proxy requirements for inputs that cannot use PGC proxy fallback.
Use `CredentialPreflightReport::from_media_paths_context(...)` when the resolved source has no
WEB/TV/APP playurl path, such as intl/Bstar inputs that should check only the intl generic
`access_key`. These forms mirror the credential the client would send: WEB playurl cookies are
optional, TV playurl requires `tv_access_key`, APP playurl accepts either generic `access_key` or
`tv_access_key` and uses provider metadata as the tie-breaker when both are stored: Bilibili
main/BALH generic keys are checked before TV keys, while `bili_intl_oauth2` keys and legacy profiles
with no provider metadata yield to TV keys. Stale optional WEB playurl cookies are warnings rather than blockers so public anonymous
requests can still proceed. Account-scoped feed inputs such as history, watch-later, and following
should add `CredentialPreflightRequirement::authenticated_web_api_cookie()` because they hit
authenticated WEB APIs before selecting media streams. Public space dynamic pages can run
anonymously and should not add that required-cookie preflight. Restricted-area proxy fallback
treats the generic `access_key` as optional: present keys are checked and may be forwarded by the
resolver, but missing keys do not block proxy URLs that authenticate themselves or allow anonymous fallback.
An explicitly selected `Input::VideoSearch` may resolve to PGC; when restricted-area proxies are
configured, embedders should apply the same proxy preflight if a generic key is present. A missing
key remains optional. Reject invalid selections before running credential preflight.
Intl/Bstar episode media and subtitle paths require the generic `access_key` used by official intl
metadata, playurl, and subtitle requests. Cover-only and danmaku-only intl episode paths should skip
that access-key requirement because they only need metadata and sidecar endpoints; metadata requests
can still include an access key when one is present.
Fixed-source inputs such as intl/Bstar and PUGV/cheese should not inherit a caller's global TV/APP
playurl credential requirements, and sidecar-only modes should skip media-stream preflight.
The report is a pure value: it lists requirement statuses, warnings/blockers, and the selected
profile's `AccessKeyRenewalDecision`, but it never mutates credential storage. When embedders accept
short links, normalize them with
`BiliClient::parse_input(...)` before deciding whether PGC proxy fallback or intl access-key
preflight may run.
Embedding projects can treat blockers as fail-fast UI, warnings as non-blocking banners, or call
`should_attempt_access_key_renewal()` before using `BiliClient::refresh_access_key(...)` and saving
the refreshed credentials through their own storage layer. The renewal predicate requires missing
non-access-key credentials to be fixed first, but present non-access-key credentials with stale,
expiring, expired, or unknown lifecycle metadata do not block a ready generic access-key refresh.
If the selected requirement uses a WEB cookie or TV `tv_access_key`, embedders can make the same
policy decision from `CredentialLifecycleCredentialStatus`: when the credential is present,
non-fresh, sourced from WEB/TV QR login, and has `refresh_token_secret_present == Some(true)`, call
the matching WEB/TV refresh primitive before retrying the media request.
Whitespace-only stored credential strings are treated as missing when lifecycle status and redacted
presence booleans are computed. Request builders trim stored credential strings before use and
omit them when the trimmed value is empty.

```rust,no_run
use bbdown_core::{
    AccessKeyLoginConfig, AccessKeyLoginCredentials, AccessKeyLoginTicketOutput, BiliClient,
    ClientConfig, CredentialKind, CredentialLifecyclePolicy, CredentialLifecycleStatus,
    CredentialPreflightMode, CredentialPreflightReport, CredentialProfileSelection,
    CredentialStore, Credentials, PlayurlMode, RestrictedAreaConfig,
};

async fn check_credentials() {
    let credentials = Credentials::default()
        .with_cookie("SESSDATA=...")
        .with_access_key("...");

    let config = ClientConfig::default().with_credentials(credentials);
    let client = BiliClient::new(config);
    let health = client.check_credential_health().await;
    let _summary = health.summary();
}

fn load_named_profile(store: &CredentialStore, profile: &str) -> bbdown_core::Result<Credentials> {
    let selection = CredentialProfileSelection::named(profile)?;
    store.load_selected_profile(&selection)
}

fn access_key_lifecycle_status(
    store: &CredentialStore,
    profile: &str,
    now_unix_millis: u64,
) -> bbdown_core::Result<Option<CredentialLifecycleStatus>> {
    let profiles = store.load_profiles()?;
    let policy = CredentialLifecyclePolicy::at_unix_millis(now_unix_millis);
    let status = profiles.profile_lifecycle_status(profile, &policy)?;
    Ok(status
        .credential_statuses
        .into_iter()
        .find(|status| status.kind == CredentialKind::AccessKey)
        .map(|status| status.status))
}

fn plan_preflight_report(
    store: &CredentialStore,
    profile: &str,
    now_unix_millis: u64,
) -> bbdown_core::Result<CredentialPreflightReport> {
    let profiles = store.load_profiles()?;
    let policy = CredentialLifecyclePolicy::at_unix_millis(now_unix_millis);
    let status = profiles.profile_lifecycle_status(profile, &policy)?;
    Ok(CredentialPreflightReport::from_client_context(
        CredentialPreflightMode::Warn,
        &status,
        PlayurlMode::Web,
        &RestrictedAreaConfig::default(),
    ))
}

fn access_key_login_ticket() -> bbdown_core::Result<AccessKeyLoginTicketOutput> {
    let config = AccessKeyLoginConfig::biliplus("https://www.bilibili.com")?;
    Ok(config.ticket()?.output())
}

fn access_key_from_balh_message(
    ticket: &AccessKeyLoginTicketOutput,
    event_origin: &str,
    message: &str,
) -> bbdown_core::Result<Credentials> {
    Ok(ticket
        .credentials_from_message(event_origin, message)?
        .credentials())
}

fn access_key_from_trusted_payload(message: &str) -> bbdown_core::Result<Credentials> {
    Ok(AccessKeyLoginCredentials::from_balh_message(message)?.credentials())
}
```

## Restricted-Area PGC Planning

The crate never ships public proxy defaults. Configure only proxy hosts you operate or trust.
Restricted-area fallback is attempted for PGC playurl region errors, not for arbitrary official API
failures.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, RestrictedArea, RestrictedAreaConfig, RestrictedAreaProxy, Selection,
};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let restricted_area = RestrictedAreaConfig::default()
        .with_area_hint(RestrictedArea::Hk)
        .with_proxy(RestrictedAreaProxy::playurl(
            "https://proxy.example/playurl",
            Some(RestrictedArea::Hk),
        ))
        .with_proxy(RestrictedAreaProxy::bilibili_api(
            "https://your-server.example/bili/api",
            Some(RestrictedArea::Hk),
        ));

    let client = BiliClient::new(ClientConfig::default().with_restricted_area(restricted_area));
    let plan = client.plan_download("ep664928", Some(Selection::Current)).await?;

    println!("planned {} entries", plan.entries.len());
    Ok(())
}
```

When fallback succeeds, entries report `StreamSource::PgcProxy` and include resolver diagnostics.
Diagnostic endpoints are reduced to origins and diagnostic messages redact common secret patterns.
The API-path example can target a self-hosted BiliRoaming-compatible service: the client requests
its `/pgc/player/web/playurl` route with `area`, `ep_id`, and an optional generic `access_key`. The
crate includes no public resolver and cannot guarantee account authorization or regional
availability. Signed media URLs returned by the service are passed unchanged into the plan for the
downstream downloader or player.

Embedding apps that race official and proxy PGC **Web playurl** routes can create separate clients
from the same configuration. `PgcWebPlayurlRoute::OfficialOnly` never attempts a proxy;
`ProxyOnly(proxy)` requests only the selected server (an API-style proxy may try both its Web and
Web v2 paths). The default `OfficialThenProxy` retains the existing region-error fallback chain.
These modes do not change the independently configured PGC metadata route described above or
TV/APP playurl routing.

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, PgcWebPlayurlRoute, RestrictedAreaConfig, RestrictedAreaProxy};

# async fn example() -> bbdown_core::Result<()> {
let selected = RestrictedAreaProxy::playurl("https://proxy.example/playurl", None);
let config = ClientConfig::default()
    .with_restricted_area(RestrictedAreaConfig::default().with_proxy(selected.clone()));
let official = BiliClient::new(config.clone()
    .with_pgc_web_playurl_route(PgcWebPlayurlRoute::OfficialOnly));
let proxy = BiliClient::new(config
    .with_pgc_web_playurl_route(PgcWebPlayurlRoute::ProxyOnly(selected)));
let (official_result, proxy_result) = tokio::join!(
    official.plan_playback("ep664928", None),
    proxy.plan_playback("ep664928", None),
);
# let _ = (official_result, proxy_result);
# Ok(())
# }
```

The caller chooses the winner, checks `PlaybackEntry` identity and `source`, and can inspect its
redacted `diagnostics` to identify the selected proxy origin and area. A proxy-only failure cannot
silently use the official playurl route. The selected proxy receives the shared
`Credentials::access_key` when present, never the Bilibili Web cookie. Dropping a planning future
cancels its in-flight requests; the core does not spawn background resolver races.

## Download Execution

Downloads are explicit. The library default keeps muxing disabled so embedding applications do not
spawn `ffmpeg` unless they opt in. `DownloadOptions::with_mux` enables the FFmpeg backend, which
defaults to MP4. Set `.with_mux_format(MuxFormat::Mkv)` to use Matroska.
Plan entries may include `ChapterTrack` values when the selected upstream player metadata exposes
usable chapter boundaries. When muxing through `MuxOptions::ffmpeg(...)`, those chapters are handed
to ffmpeg as temporary ffmetadata and the returned `MuxReport::chapter_count` records how many
chapters were included. With muxing disabled, chapters remain metadata on the plan entry and no
chapter sidecar is written.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DanmakuFormat, DownloadMode, DownloadOptions, DownloadPathTemplates,
    MuxOptions, RetryPolicy, StreamSelection, SubtitleAiPolicy,
};
use std::time::Duration;

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let options = DownloadOptions::new("downloads")
        .with_stream_selection(StreamSelection::video(80))
        .with_download_mode(DownloadMode::All)
        .with_retry_policy(RetryPolicy::new(3, Duration::from_millis(250)))
        .with_download_idle_timeout(Some(Duration::from_secs(30)))
        .with_cover(true)
        .with_subtitles(true)
        .with_subtitle_ai_policy(SubtitleAiPolicy::PreferNonAi)
        .with_danmaku(true)
        .with_danmaku_format(DanmakuFormat::Ass)
        .with_path_templates(
            DownloadPathTemplates::new()
                .with_output_dir("{title}-{entry_count:02}")
                .with_entry_dir("{index:03}-{entry_title}-{content_id}")
                .with_mux_file_stem("{index:03}-{entry_title}"),
        )
        .with_mux(MuxOptions::ffmpeg("ffmpeg"));

    let report = client
        .download_input("BV1qt4y1X7TW", None, options)
        .await?;

    println!("wrote {} entries", report.entries.len());
    Ok(())
}
```

Use the `*_with_progress` download methods when an embedding application needs progress callbacks
without parsing CLI output. `DownloadProgressEvent` is emitted for plan start/completion, entry
start/completion/failure, file start/chunk/completion/failure, transfer-byte and transfer-diagnostic
events, mux start/completion/failure, and plan completion/failure/cancellation. The callback is
synchronous and should stay lightweight; send
events into an application channel if UI updates or database writes may block the download task.

The published `0.9.0` release adds `DownloadProgressEvent::TransferBytesReceived` and
`DownloadProgressEvent::TransferDiagnostic`. The byte event is emitted for each response-body chunk
consumed from `bytes_stream()` after status/header checks and before body-length validation or
writing; a rejected body that is not read contributes zero. Counts follow the client's transparent
content-decoding configuration,
so they are not compressed entity bytes or all wire traffic. Sum `bytes_delta` to count consumed
body bytes; `bytes_received` is the cumulative count for that request and must not be summed
again. A whole-file HTTP error response such as 404 or 500 that is rejected before body consumption
finishes with `InvalidResponse` and reports zero received body bytes. This is distinct from
`FileProgress.bytes_written`.
Byte-event `request_id` starts at 1 and is scoped to one file-transfer operation; do not combine
requests across files or standalone probe calls by ID alone. Diagnostic request ID and phase fields
are optional for operation-level outcomes. The `phase` distinguishes automatic probes, shard probes,
range chunks, whole-file requests, and standalone probes. Events include only a parsed host and
optional file context, never the request URL. Diagnostics carry typed selection/exclusion, retry,
whole-file fallback, and request-finished outcomes without upstream error strings. Coverage includes
file responses (media and sidecars) and CDN probes/ranges, not metadata, playurl, or authentication
API requests. A selected candidate passed compatibility preflight only; selection does not prove
full-representation identity. A cancelled/dropped request may have no terminal outcome, while its
earlier byte deltas remain valid. These APIs are included in the published `0.9.0` crate. Shard
candidate selection/exclusion is emitted after all candidate
probes finish as an operation-level diagnostic (`request_id: None`, `phase: ShardProbe`), rather
than reusing a probe ID whose `RequestFinished` event has already been emitted. The shard-probe phase
is retained when no compatible group is available and transfer falls back. Host labels contain only
a parsed host and optional port, never a URL path, query, or credentials. Probe timeouts use
`TimedOut`; span/probe failures use `ProbeFailed`, while `SizeMismatch` is reserved for an explicit
total-size mismatch. Byte deltas still count the chunks actually consumed. For resumed-body
`IncompleteBody`/`OversizedBody` classification, expected length comes from the declared
`Content-Range` span when present, or from the remaining expected total otherwise. This diagnostic
classification does not relax response-length validation or resume rollback.
Scheme-only candidate differences use `SchemeMismatch` (`scheme_mismatch`); `PathQueryMismatch`
(`path_query_mismatch`) is reserved for an actual path or query difference. These reasons describe
the existing same-scheme compatibility policy and do not change candidate compatibility.
For whole-file requests, a successful `RequestFinished` is emitted before `FileCompleted`, and only
after the response body is consumed and flushed, its length is validated, and any required file
replacement succeeds. A resume already complete when the server responds with HTTP 416 follows this
same completion path to avoid a duplicate success event. A file operation that ends in failure or
cancellation does not emit `FileCompleted`; cancellation or dropping may still leave a request
without a terminal diagnostic.

The sink opts into these events by default. A sink can override `wants_transfer_diagnostics()` to
return `false`; `NoopDownloadProgress` already does so. For example, the event fields can be handled
without assuming operation-level diagnostics have a request ID or phase:

```rust,no_run
use bbdown_core::DownloadProgressEvent;

fn inspect_transfer_event(event: &DownloadProgressEvent) {
    match event {
        DownloadProgressEvent::TransferBytesReceived {
            request_id,
            phase,
            host,
            bytes_delta,
            bytes_received,
            ..
        } => eprintln!("request={request_id} phase={phase:?} host={host:?} +{bytes_delta} ({bytes_received})"),
        DownloadProgressEvent::TransferDiagnostic {
            request_id,
            phase,
            host,
            diagnostic,
            ..
        } => eprintln!("request={request_id:?} phase={phase:?} host={host:?} {diagnostic:?}"),
        _ => {}
    }
}
```

For a standalone measurement, `probe_media_cdns_with_progress` accepts the same client, stream, and
host options as `probe_media_cdns`, plus a progress sink:

This API is included in the published `0.9.0` crate.

```rust,no_run
use bbdown_core::{
    BiliClient, DownloadProgressSink, MediaHostOptions, MediaStream, Result,
    probe_media_cdns_with_progress,
};

async fn probe(
    client: &BiliClient,
    stream: &MediaStream,
    progress: &impl DownloadProgressSink,
) -> Result<()> {
    let _results = probe_media_cdns_with_progress(
        client,
        stream,
        &MediaHostOptions::default(),
        progress,
    )
    .await?;
    Ok(())
}
```

Standalone events have `None` for entry and file context, and request IDs restart for each call. The
existing `probe_media_cdns` remains available and runs without transfer events.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DownloadOptions, DownloadProgressEvent, DownloadProgressSink,
};

struct ProgressLogger;

impl DownloadProgressSink for ProgressLogger {
    fn on_download_progress(&self, event: &DownloadProgressEvent) {
        eprintln!("{event:?}");
    }
}

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let progress = ProgressLogger;
    let report = client
        .download_input_with_progress(
            "BV1qt4y1X7TW",
            None,
            DownloadOptions::new("downloads"),
            &progress,
        )
        .await?;

    let summary = report.summary();
    println!(
        "wrote {} files across {} entries ({} bytes newly written)",
        summary.file_count, summary.entry_count, summary.bytes_written
    );
    Ok(())
}
```

Archive-aware flows have matching `download_plan_with_archive_decision_with_progress` and
`download_plan_with_archive_preflight_decision_with_progress` methods. The existing non-progress
methods remain available and use a no-op sink. Treat `plan_completed`, `plan_failed`, and
`plan_cancelled` as mutually exclusive terminal states for a download task. `plan_cancelled` is
emitted for explicit archive duplicate cancellation and for downloads cancelled through a
`DownloadCancellationToken`. Token-triggered cancellation returns `Error::Cancelled`; use
`Error::is_cancelled()` when UI code needs to separate a user stop from ordinary failures. Explicit
archive duplicate cancellation is a preflight decision path, so callers should use the duplicate
decision/report state instead of treating every `plan_cancelled` event as `Error::Cancelled`.

```rust,no_run
use bbdown_core::DownloadProgressEvent;

fn apply_progress(event: &DownloadProgressEvent) {
    match event {
        DownloadProgressEvent::FileProgress {
            path,
            bytes_written,
            expected_size,
            ..
        } => {
            eprintln!("{path:?}: {bytes_written}/{expected_size:?}");
        }
        DownloadProgressEvent::PlanCompleted { .. } => eprintln!("download completed"),
        DownloadProgressEvent::PlanFailed { error, .. } => eprintln!("download failed: {error}"),
        DownloadProgressEvent::PlanCancelled { error, .. } => {
            eprintln!("download cancelled: {error}");
        }
        _ => {}
    }
}
```

Use the `*_with_cancellation` or `*_with_progress_and_cancellation` download variants when a UI,
task supervisor, or cache server needs to stop work explicitly. A token can be cancelled from any
task with `cancel()` or `cancel_with_reason(...)`. Cancellation is checked during planning, before
new entries and sidecars, while waiting for retry backoff, while sending HTTP requests, while
streaming response bodies, and while waiting for `ffmpeg` muxing. Newly created partial files are
removed on cancellation; resumed files are truncated back to the pre-attempt size; already completed
entries remain valid and are counted in the terminal event.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DownloadCancellationToken, DownloadOptions, DownloadProgressEvent,
    DownloadProgressSink,
};

struct UiProgress;

impl DownloadProgressSink for UiProgress {
    fn on_download_progress(&self, event: &DownloadProgressEvent) {
        // Forward the event into the application's UI or task-state channel.
        eprintln!("{event:?}");
    }
}

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let progress = UiProgress;
    let cancellation = DownloadCancellationToken::new();

    let cancel_from_ui = cancellation.clone();
    tokio::spawn(async move {
        // Replace this with the application's cancel button, task shutdown, or HTTP disconnect.
        wait_for_user_cancel().await;
        cancel_from_ui.cancel_with_reason("user cancelled download");
    });

    let result = client
        .download_input_with_progress_and_cancellation(
            "BV1qt4y1X7TW",
            None,
            DownloadOptions::new("downloads"),
            &progress,
            &cancellation,
        )
        .await;

    if let Err(error) = &result {
        if error.is_cancelled() {
            eprintln!("download stopped by caller: {error}");
        }
    }

    result.map(|_| ())
}

async fn wait_for_user_cancel() {}
```

The same configuration surface can be combined when a downstream task needs stable UI state,
explicit cancellation, preferred audio, and subtitle filtering:

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DownloadCancellationToken, DownloadOptions, DownloadProgressEvent,
    DownloadProgressSink, StreamSelection, SubtitleAiPolicy,
};

struct TaskProgress;

impl DownloadProgressSink for TaskProgress {
    fn on_download_progress(&self, event: &DownloadProgressEvent) {
        match event {
            DownloadProgressEvent::PlanCompleted { .. }
            | DownloadProgressEvent::PlanFailed { .. }
            | DownloadProgressEvent::PlanCancelled { .. } => {
                eprintln!("terminal task state: {event:?}");
            }
            _ => {}
        }
    }
}

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let cancellation = DownloadCancellationToken::new();
    let options = DownloadOptions::new("downloads")
        .with_stream_selection(StreamSelection::audio_language("Japanese"))
        .with_subtitles(true)
        .with_subtitle_ai_policy(SubtitleAiPolicy::PreferNonAi);

    let report = client
        .download_input_with_progress_and_cancellation(
            "BV1qt4y1X7TW",
            None,
            options,
            &TaskProgress,
            &cancellation,
        )
        .await?;

    let summary = report.summary();
    eprintln!("{} files, {} bytes", summary.file_count, summary.total_bytes);
    Ok(())
}
```

Use `bbdown plan` or `BiliClient::plan_download` first when a UI needs to present quality choices.
`StreamSelection::video`, `StreamSelection::audio`, and `StreamSelection::new` select exact DASH
stream ids from the plan. `StreamSelection::audio_language("ja-JP")` or
`StreamSelection::new(None, Some(30280)).with_audio_language("Japanese")` selects the first DASH
audio stream whose `MediaStream.language` or `language_doc` matches the requested value
case-insensitively. Explicit stream selection is included in archive content keys, so different
chosen qualities or audio languages do not satisfy one another's duplicate preflight.
Use `DownloadMode::VideoOnly`, `AudioOnly`, `SubtitleOnly`, `DanmakuOnly`, or `CoverOnly` when an
embedding caller wants one output kind. Sidecar-only modes do not require media streams and never
spawn muxing; video-only and audio-only modes select only the matching DASH stream. Use the
mode-aware planning APIs before `DownloadPreflight::inspect` when the later download options use a
non-default mode.
`DownloadPlan` preserves raw subtitle AI metadata through `SubtitleTrack::is_ai_generated`,
`ai_type`, and `ai_status`. Use `DownloadOptions::with_subtitle_ai_policy(...)` to include all
subtitle tracks, prefer non-AI tracks for the same language, exclude AI tracks, or download only AI
tracks. Non-default subtitle AI policies participate in archive keys because they change the
sidecar set.
Danmaku sidecars default to `DanmakuFormat::Xml`; use `DanmakuFormat::Ass` for ASS-only output, or
`DownloadOptions::with_danmaku_formats([DanmakuFormat::Xml, DanmakuFormat::Ass])` when the
embedding UI needs to keep both XML and ASS sidecars.
`DownloadPathTemplates` customizes the output root, entry directory, and muxed file stem while
keeping the media and sidecar filenames stable. Template strings render one path component and are
sanitized after expansion. Output templates can use `{title}` and `{entry_count}`; entry and mux
templates can use `{title}`, `{entry_title}` or `{page_title}`, `{index}` or `{page}`, `{aid}`,
`{bvid}`, `{cid}`, `{epid}`, and `{content_id}`. Numeric placeholders accept zero padding such as
`{index:03}`. Entry templates must render a unique directory name for every selected entry; include
`{index}` or `{content_id}` when titles may repeat. If an embedding application shows archive
preflight results before downloading, build the preflight with the same `DownloadOptions` and
templates that will later be passed to execution.

The crate default preserves media URLs exactly as planned. Embedding applications that need
BBDown-like PCDN avoidance or a custom UPOS host can set `MediaHostOptions` on `DownloadOptions`.
The policy applies only to DASH and FLV media candidates; cover, subtitle, and danmaku sidecar URLs
are not rewritten.

```rust,no_run
use bbdown_core::{DownloadOptions, MediaHostOptions};

let options = DownloadOptions::new("downloads").with_media_hosts(
    MediaHostOptions::bbdown_cli_default()
        .with_upos_host("upos-sz-mirrorcoso1.bilivideo.com"),
);
```

For an ordered CDN host pool, optional Range probing, and parallel media transfer, combine the
builders below:

```rust,no_run
use bbdown_core::{DownloadOptions, MediaHostOptions};

let options = DownloadOptions::new("downloads")
    .with_media_hosts(
        MediaHostOptions::new().with_cdn_hosts(["edge-a.example", "edge-b.example"]),
    )
    .with_cdn_probe(true)
    .with_cdn_parallelism(4);
```

Large host pools can call `MediaHostOptions::with_original_after_cdn_hosts(1)` so the donor's
normal media candidate follows the first configured CDN before the remaining hosts. It still
obeys the configured host-replacement policy. The default keeps this candidate after the whole
explicitly configured pool. Probe ranking can reorder the first eight candidates, including the
donor, but never probes the entire regional list at once.

CDN probing and parallel transfer affect DASH/FLV media only; sidecar URLs are unchanged. The
parallelism default is 1 (disabled), and values 2 through 8 enable parallel transfer. Invalid API
values are rejected when validating or executing a download. Probe and shard requests require
valid HTTP Range responses with a consistent total length. When the plan has no size, an opt-in
probe first uses a bounded `bytes=0-0` request to discover it. Existing non-empty partial files use
the regular resume path without probe reordering; symlink, multiply linked, and special-file
targets use the regular download path. On Unix, a no-resume fresh download can shard over an
existing single-link regular file; non-Unix builds conservatively use the regular path for
existing files.
Sharding groups candidates only when their sampled prefix, URL scheme,
path, and query match. Each shard is fetched once from its selected CDN, with a failed range retried
on another candidate. Parallelism 8 can use up to 8 simultaneous Range requests. This removes the
baseline CDN's full-file verification transfer, but the prefix and size checks cannot prove that
later bytes are identical across hosts. A differing edge can silently splice chunks from another
version into the completed file. Speedups are not guaranteed, and host rewriting is not proof
that a signed URL is valid on another CDN. After the complete sharded file is published,
`DownloadProgressEvent::CdnShardCompleted` reports each shard's source host and bytes. Discarded
staging bytes are not reported as progress. The event excludes signed URL paths and queries;
summing its bytes by host shows the published file's transfer distribution.

Embedders can call `probe_media_cdns(client, stream, media_hosts)` to inspect the current signed
representation before downloading. It reads at most 64 KiB from each of up to 8 candidates and
returns host-only labels, success, elapsed time, throughput, and total size in `CdnProbeResult`.
When the size is unknown, the 64 KiB budget includes a one-byte size-discovery request; reported
throughput measures only the subsequent sample request.
Only call it in response to an explicit user action: every probe makes live requests to CDN hosts.

## Download Archive And Duplicate Decisions

Embedding applications should keep duplicate handling explicit. Inspect a plan with
`DownloadPreflight`, show the existing archive records or output conflict to the user, then call the
executor with the same preflight and chosen `DuplicateDecision`. The crate does not prompt. If the
application serializes a preflight between display and execution, store the full preflight object so
`KeepBoth` keeps avoiding archive-only output directories that were reserved during inspection. The
executor validates that the preflight still matches the current archive before applying the decision,
so callers should reinspect when another process may have updated the archive.
Archive matching is output-aware for single-output modes and danmaku formats, so ASS-only or
multi-format danmaku downloads do not satisfy XML-only danmaku preflights.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DownloadArchive, DownloadOptions, DownloadPreflight,
    DuplicateDecision, MuxOptions,
};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let plan = client.plan_download("BV1qt4y1X7TW", None).await?;
    let options = DownloadOptions::new("downloads").with_mux(MuxOptions::Disabled);
    let archive_path = "downloads/archive.json";
    let mut archive = DownloadArchive::load(archive_path)?;
    let preflight = DownloadPreflight::inspect(&plan, &options, Some(&archive))?;

    if preflight.requires_decision() {
        println!(
            "{} possible duplicate records",
            preflight.archived_records.len()
        );
        if let Some(conflict) = &preflight.output_conflict {
            println!("output exists: {}", conflict.path.display());
        }
    }

    let decision = if preflight.requires_decision() {
        DuplicateDecision::KeepBoth
    } else {
        DuplicateDecision::Cancel
    };
    let report = client
        .download_plan_with_archive_preflight_decision(
            &plan,
            options,
            &mut archive,
            &preflight,
            decision,
        )
        .await?;
    archive.save(archive_path)?;

    println!("wrote {}", report.output_dir.display());
    Ok(())
}
```

`DuplicateDecision::Replace` removes the existing planned output root before a fresh download when
that root already exists, then the completed record replaces any stale archive record that pointed at
the same output path. `DuplicateDecision::KeepBoth` writes to the next suffixed output root and keeps
prior archive records, including archive-only records whose old output directory has been removed.
If a UI chooses to cancel after a duplicate preflight, stop after preflight and do not call the
download executor. Passing `DuplicateDecision::Cancel` with a no-conflict preflight is a safe
continue path: if an output conflict appears before execution, the executor reports it instead of
implicitly replacing the new output root. Archive records contain content identity, absolute output
paths, entry ids, absolute sidecar paths, absolute mux output paths, and completion timestamps; they
do not contain media URLs or credentials. Entry identities use aid/cid media ids instead of optional
BVID or episode ids, so a PGC episode planned through an episode URL can match a later BV/av plan for
the same media even when one plan lacks a BVID.
Use `DownloadArchive::records_for_plan_with_mode` for mode-specific archive lookups, or
`records_for_plan` when a UI wants to show every archive record for the same content across all
download modes.
`DownloadPreflight::inspect` also treats archive records with the same planned output path as
duplicates, even when the content identity differs and the old output directory is no longer on
disk. Store the archive at a JSON file path outside the chosen output root and any archive save
sidecar paths; `DownloadArchive::save` rejects directory targets. If the archive path is a symlink,
`DownloadArchive::save` updates the symlink target instead of replacing the link itself.

Append-only danmaku refresh is a separate archive-driven operation for already downloaded entries.
Plan the same input and selection with `DownloadMode::DanmakuOnly`, load the archive, then call
`BiliClient::update_danmaku_for_archive`. Danmaku-only planning keeps the refresh independent from
media playurl availability. The method matches archive entries by aid/cid, downloads the current XML
danmaku payload, append-merges new comments into `danmaku.xml`, regenerates selected derived formats
such as ASS, updates the archive entry sidecar list, and returns a typed `DanmakuUpdateReport` with
per-entry existing, fetched, and appended comment counts. XML is always the canonical update target;
`DanmakuUpdateOptions::with_danmaku_formats([DanmakuFormat::Ass])` adds or refreshes `danmaku.ass`
from the merged XML.

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DanmakuFormat, DanmakuUpdateOptions, DownloadArchive, DownloadMode,
};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let plan = client
        .plan_download_with_mode("BV1qt4y1X7TW", None, DownloadMode::DanmakuOnly)
        .await?;
    let archive_path = "downloads/archive.json";
    let mut archive = DownloadArchive::load(archive_path)?;
    let report = client
        .update_danmaku_for_archive(
            &plan,
            &mut archive,
            DanmakuUpdateOptions::default().with_danmaku_formats([DanmakuFormat::Ass]),
        )
        .await?;
    archive.save(archive_path)?;

    println!("updated {} entries", report.entries.len());
    Ok(())
}
```

Callers that manage sidecar storage themselves can use `merge_xml_append_only(existing, fetched)`
to apply the same XML-level append-only merge without touching `DownloadArchive`.

Use `DanmakuUpdatePolicy::Preserve` with `stage_preserving_danmaku_update_for_archive_file` when
an embedding application must retain XML history and publish the archive with the sidecars. ASS
output is regenerated from merged XML rather than preserving the previous ASS document.
The staged value exposes an immutable report, updated archive snapshot, staged file list, and
per-file ASS event statistics. Each staged file exposes its destination path, expected original
bytes when present, and complete output bytes. The caller can inspect those values before consuming
the stage with `publish()`:

```rust,no_run
use bbdown_core::{
    BiliClient, ClientConfig, DanmakuFormat, DanmakuUpdateOptions, DanmakuUpdatePolicy,
    DownloadMode,
};

#[tokio::main]
async fn main() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let plan = client
        .plan_download_with_mode("BV1qt4y1X7TW", None, DownloadMode::DanmakuOnly)
        .await?;
    let staged = client
        .stage_preserving_danmaku_update_for_archive_file(
            &plan,
            "downloads/archive.json",
            DanmakuUpdateOptions::default()
                .with_danmaku_formats([DanmakuFormat::Xml, DanmakuFormat::Ass])
                .with_update_policy(DanmakuUpdatePolicy::Preserve),
        )
        .await?;
    for file in staged.files() {
        println!("staged {} bytes for {}", file.output_bytes().len(), file.path().display());
    }
    for stats in staged.ass_statistics() {
        println!("ASS generated {} events", stats.generated_events);
    }
    let report = staged.publish()?;
    println!("updated {} entries", report.entries.len());
    Ok(())
}
```

The stage captures expected contents before publication and revalidates them before choosing the
destination. `StagedDanmakuFile::path()` reports the selected destination resolved through
parent-directory symlinks; publication revalidates logical aliases against that destination.
Publication preparation captures existing target permissions, applies them to output and recovery
files, and rechecks them before replacing targets. This covers Unix mode bits or the portable
read-only setting. New outputs retain the default creation permissions.
Windows deletion temporarily clears read-only attributes on replaced targets. A failed deletion
restores the original attribute, and rollback restores captured attributes on recovered files.
Coordinate File Provider materialization and any concurrent writer around this
operation; validation detects changes but does not lock external writers. Detected publication
errors trigger rollback, and errors that prevent complete rollback identify retained recovery
files. A successful call does not provide crash or power-loss atomicity across the sidecars and
archive. `Preserve` retains XML history and appends only unmatched fetched comments. A positive ASCII
decimal id in `p[7]` is preferred and canonicalized across leading zeros: the same id matches even
when fetched metadata or text changes, while a different id appends even when text matches. Missing,
zero, or invalid ids fall back to the complete `p` attribute plus decoded text. Only `<d>` elements
without a namespace or in the `<i>` root's namespace participate in matching and ASS rendering;
existing elements in unrelated namespaces remain preserved as unknown XML. Appended comments
carry required namespace declarations from the fetched document, preserving their bindings when
equivalent root namespaces use different prefixes or default declarations. Appending between
different root namespaces fails. Every selected ASS file is rebuilt from the complete merged XML;
old custom styles and events are discarded. Without an
XML baseline, old ASS events are not used as history and generated ASS reflects only the fetched XML
payload. `ass_statistics()` reports `generated_events` for each ASS output.

## Endpoint Overrides

Use endpoint builders for tests, local mocks, or controlled gateway deployments.

```rust,no_run
use bbdown_core::{ClientConfig, EndpointConfig};

let endpoints = EndpointConfig::default()
    .with_api_base("http://127.0.0.1:8080")
    .with_pgc_base("http://127.0.0.1:8080")
    .with_comment_base("http://127.0.0.1:8081");

let config = ClientConfig::default().with_endpoints(endpoints);
```

## Compatibility Guidance

- Build configuration values with `Default`, `new`, and `with_*` methods rather than struct
  literals.
- Read output models by field access or serde serialization; avoid constructing output structs in
  downstream code unless a test really needs a local fixture.
- Keep credentials, QR login scan URLs, QR payloads, and credential-health raw request details out
  of logs and crash reports.
- Treat restricted-area proxy hosts as trusted infrastructure because media URLs and access keys may
  pass through them.
