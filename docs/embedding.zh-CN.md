[ [English](embedding.md) | 简体中文 ]

# 嵌入指南

## 范围

`bbdown_core` crate 以 `bbdown-core` package 发布，为 Rust 项目提供集成 API，涵盖类型化的
Bilibili 元数据、下载计划、媒体下载、字幕和弹幕旁路文件、二维码登录状态、批量集合解析，以及
受限区域代理诊断；调用方无需通过 shell 启动 CLI。

`0.9.0` 包含 CDN 传输诊断，以及通过 WBI 签名的个人空间动态 feed 请求（包括分页续页）。
已发布的 `0.8.0` 包含分阶段暂存并保留历史的弹幕刷新，以及显式账号身份查询。更早发布的
`0.7.0` 增加了显式 CDN 主机池、探测和并行传输选项，以及独立的 PGC Web playurl 路由选择器。
这些网络操作仍由调用方显式选择；crate 不会根据 CLI 内置目录自动路由请求。配置应优先使用构造器和
builder 风格 API，并将元数据和 plan 结构体视为只读输出。这样 crate 增加字段时，嵌入代码更不容易
受到影响。
单视频相关推荐和有界元数据分页 API 于 `bbdown-core` `0.10.0` 引入。使用这些 API 需要 `0.10`
依赖版本线；`0.9.0` 不包含这些 API。`0.11.0` 源码版本增加 `VideoSearchQuery`、PGC 时间表与索引、热门视频和排行榜 metadata API，也包含国内 PGC 分集分组和搜索结果选中后的 PGC 识别。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性；[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)页面列出 CLI 归档。

## 仅规划

对原始 CLI 风格输入使用 `BiliClient::plan_download`，也可以自行解析 `Input` 后调用
`BiliClient::plan`。当 UI 或 archive preflight 绑定到单独下载模式时，使用
`BiliClient::plan_download_with_mode` 或 `BiliClient::plan_with_download_mode`，这样
sidecar-only 模式不会要求解析媒体 stream。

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

Season 和 media 输入需要显式 `Selection`，除非输入本身已经标识某个分集。这是有意设计，
避免 library 意外规划整季内容。

## 播放请求规格

当播放器、缓存服务器或 HTTP proxy 需要选中媒体的请求数据，而不是执行文件下载时，使用
`BiliClient::plan_playback`。返回的 `PlaybackPlan` 来自和 `DownloadPlan` 相同的 resolver
路径，因此输入解析、selection、受限区域回退、intl 访问和选中流的 source reporting 会保持一致。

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

每个 `PlaybackVariant` 包含选中的 DASH 视频/音频请求规格，或 FLV 分段请求规格。
`MediaRequestSpec` 包含主 URL、备用 URL、HTTP headers、mime type、上游提供时的 exact
codec 字符串、codec-family metadata、可选音频 `language` / `language_doc` metadata、码率、
尺寸、时长、大小和 cache key。
`PlaybackVariant.selection_hints` 包含 `avplayer` profile，其中有 `playable`、`preferred`、
`score`、已知时的 exact `video_codec` / `audio_codec` 字符串、codec-family 字段、
`format_key` 和机器可读 reason code。下游客户端可以用 `PlaybackCodecPreference` 按自己的
H.264、HEVC、AV1 或其它 codec 顺序给 variants 排序，然后在交给平台播放器前验证存在的 exact
codec 字符串。cache key 会对 source URL 做 hash，
避免暴露明文，同时保留 query-string 的资源身份。`PlaybackEntry.cache_key` 标识所选内容，
`PlaybackVariant.cache_key` 组合一个可播放 variant 里的媒体 cache keys，
`PlaybackEntry.abr.groups` 按低到高 level 顺序列出 codec/mime-compatible switching
groups，而 `PlaybackVariant.abr` 会指向该 variant 所在的 group 和 level。cache server 可以
用 `MediaCacheKey` 存储已获取媒体，用 `PlaybackVariantCacheKey` 保留已完成 variants，并在
ABR policy 升级或降级时保留下层或曾访问过的兼容 level。crate 不实现播放任务状态、HLS
playlist 生成、segment serving、retention、cleanup、AVPlayer event/VOD playlist 切换或
library 注册。下游播放器和缓存服务器负责这些部分，并可把 `PlaybackPlan` 作为稳定的 HTTP
request contract。

如需 BBDown-compatible TV HTTP playurl 解析，可设置
`ClientConfig::with_playurl_mode(PlayurlMode::Tv)`；需要 mock 或代理时配置
`EndpointConfig::with_tv_api_base`；TV 端点需要账号访问时提供 `Credentials::tv_access_key`。
TV mode 当前适用于普通视频和 PGC 分集。
如需 BBDown-compatible APP gRPC playurl 解析，可设置
`ClientConfig::with_playurl_mode(PlayurlMode::App)`。普通视频 mock 或代理使用
`EndpointConfig::with_app_grpc_base`，PGC mock 或代理使用
`EndpointConfig::with_app_pgc_grpc_base`；普通视频和 PGC 默认都使用
`https://grpc.biliapi.net`。APP mode 会优先使用 Bilibili main/BALH 通用
`Credentials::access_key`，再回退到 `Credentials::tv_access_key`；如果 generic key 来自 intl OAuth，请通过
`ClientConfig::with_access_key_provider(Some(AccessKeyProvider::BiliIntlOauth2))` 告诉 core，
这样 APP mode 会优先使用 TV key，只有没有 TV key 时才回退到该通用 key。没有 provider
metadata 的旧版 credential 也会为了兼容保留 APP TV-key-first 行为。它会输出
`StreamSource::NormalApp` 或 `StreamSource::PgcApp`，并把 protobuf DASH/FLV 媒体规范化到与
HTTP modes 相同的 `StreamSet` 和 `PlaybackPlan` 表面。PGC APP gRPC 失败如果带有可识别的
restricted 或 preview-only 信号，仍会进入已配置的 restricted-area HTTP playurl proxy
fallback；但 proxy URL 只会接收通用 `Credentials::access_key`。这些信号可以来自区域限制消息、
APP permission-denied gRPC status 或 PGC response-body metadata。非零 gRPC status 会从 initial headers 和
trailing metadata 里读取。APP DASH 的分辨率和帧率 metadata 会保留到 `MediaStream` /
`PlaybackPlan` 输出。APP 数值 codec id 会暴露为 `codec_family` metadata，不会伪造 exact
MP4 codec 字符串。多个 APP legacy FLV 分段清晰度会压缩为最高质量的一组 segment，因为当前
`StreamSet` schema 把 legacy FLV 表示为单个有序 segment 列表。

## 批量和集合输入

`BiliClient::resolve_input` 接受 CLI 风格原始输入，例如 B23 短链接、`fav...`、`mid...`、
`collection...`、`series...`、`recommendations`、`related:<video>`、`history`、`watch-later`、`following`、
canonical 收藏夹 `/list/ml...` URL、path-based `/medialist/.../ml...` URL、空间合集 URL、
空间系列 URL、B 站首页、需要登录态的 `/account/history`、`/watchlater` 和
`/list/watchlater` 页面，以及动态 feed 页面。批量输入会解析为
`ResolvedContent::Collection`，其中包含完整 collection metadata 和选中的条目。
owner-scoped 空间列表 URL 会保留 uploader mid，让解析器可以使用较新的空间合集和系列
API。不带 selector 时，集合类输入会选择全部解析条目；传入 `Selection::Page(index)` 可
选择一个条目，传入 `Selection::Indices(...)` 可选择 index 列表和范围，传入
`Selection::Latest` 可选择上游列表顺序中的第一个解析条目。空集合会表示为空 item 列表，
而不是 missing-field 错误。

### 普通视频搜索

这些搜索 API 包含在 `v0.11.0` 源码版本中。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性。

使用 `BiliClient::search_videos` 和 `VideoSearchQuery` 获取普通视频关键词搜索的一页 metadata。
每页最多读取 20 条上游记录，不会按本地 page-size 设置截断；页码必须为正数。
`VideoSearchQuery::new` 默认页码为 1，排序为 `VideoSearchOrder::TotalRank`，需要时可使用
`with_page` 和 `with_order` 修改。每次调用最多发起两次 API 请求（导航和搜索），每个 JSON 响应上限为
1 MiB，并使用已配置的请求超时。搜索使用配置的 `api_base`，这两个搜索请求均为匿名请求，不会收到已配置的
credentials 或 Cookie。显式选择结果后，普通视频 hydration 会遵循现有 credential profile 规则。

关键词去除首尾空白后须为 1 至 200 个 UTF-8 字节，且不能包含控制字符；不符合要求的值会被拒绝，不会截短。
WBI 签名和发送请求前，搜索规范化会移除 ASCII `!`、`'`、`(`、`)` 和 `*`，并再次去除首尾空白；
规范化后若关键词为空，则会报错拒绝请求。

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

该示例只搜索一次，将这一页的条目交给 UI 选择，并从选中条目的 BVID 或 aid 规划。请将
`choose_row_from_ui` 替换为应用自己的 UI；它应返回从传入 `items` 中选择的零基行偏移，或在用户尚未选择时返回
`None`。
这个直接 ID 示例用于锁定展示的普通视频身份，并沿用现有直接视频解析行为；它不会携带搜索选择上下文来识别 PGC。
PGC 自动识别只在通过 `Input::VideoSearch` 选择时运行，该路径会重新查询。此路径确认 PGC 分集后，后续操作可使用
plan 返回的 `epid` 构造 `Input::Episode(epid)`，以保持在同一分集。

`VideoSearchOrder` 支持综合排序、播放量、发布时间、弹幕量、收藏量和评论量，对应上游值分别为
`totalrank`、`click`、`pubdate`、`dm`、`stow` 和 `scores`。`VideoSearchPage` 提供 `page`、
`page_size`、`total`、`total_pages`、`next_page` 和 `items`。`page` 使用服务端返回的正页码；响应缺少该字段时
回退为请求页码。`next_page` 根据实际 `page` 计算。搜索条目包含可选 BVID、aid、cid，以及标题、作者、时长、
发布时间、各类计数、封面 URL 和描述；JSON 字段使用 snake_case，上游没有提供的标识会保持缺失。

对 `Input::VideoSearch`，`resolve_input`、`plan`、`plan_download` 和 `plan_playback` 必须显式传入 `Selection::Page`、
`Selection::Indices` 或 `Selection::All`。序号从 1 开始，作用于本次重新查询后经筛选和去重的条目；
上游顺序可能变化，因此索引不会锁定之前展示的页面快照。`All` 只表示本次调用取到的单页。
如果应用刚展示了一页 `VideoSearchPage`，并且用户选择了其中一个条目，请用该条目的 BVID 或 aid 构造
`Input::Bvid` 或 `Input::Aid` 后直接调用 `plan`，如上例所示，这样会规划用户实际选中的稳定身份。
选中结果会经普通视频解析器补充 metadata；普通 UGC 结果按集合方式规划时只使用其第一个视频分 P（P1）。
如需选择其他分 P，可用选中条目的 BVID 或 aid 作为普通视频输入，再在那里选择分 P。
独立 `search_videos` 调用仍然只有 metadata。搜索通过 `api_base` 请求
`/x/web-interface/nav` 和 `/x/web-interface/wbi/search/type`；所选服务必须同时支持这两个端点。
PGC Web playurl 路由不代表支持搜索。搜索结果仍是普通视频 collection 条目，不会新增 PGC 分集字段。若选中 BVID 或 aid
的官方 `view` 响应在 `data.redirect_url` 中返回 `bilibili.com` 或 `www.bilibili.com` 下匹配
`/bangumi/play/ep<ID>` 的分集链接，解析器会通过配置的 PGC metadata 路由请求
`/pgc/view/web/season?ep_id=<ID>`（默认路由使用 `pgc_base`；service-only 路由需要 `Season` capability）。
只有返回的 season 包含该分集且 aid 与选中视频一致时才接受识别。规划、播放和下载会保留已确认的 epid 和 cid。
无法确认的分集重定向会明确报错，不猜测 PGC 身份，也不会把普通错误解释为区域限制。确认的 PGC 分集沿用现有
PGC Web playurl 路由；Web 和 APP 沿用现有受限区域代理回退。TV playurl 语义不变。搜索 `api_base`、
PGC metadata `pgc_base` 和 `PgcWebPlayurlRoute` 是分开的设置；`PgcMetadataRoute` 独立选择下文描述的国内分集/season 与 media-review metadata 路由。是否可用取决于所选服务和调用方访问权限。

`Input::VideoSearch` 和 `VideoCollectionKind::Search` 新增了公开枚举分支；下游穷尽匹配需要处理这些分支。
现有 input 类型的运行时行为保持不变。

### 热门视频 metadata

此 API 包含在 `v0.11.0` 源码版本中。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性。

调用 `BiliClient::popular_videos` 获取一页有界 metadata。默认查询页码为 1、每页 20 条；每页条数范围为 1–20。

```rust,no_run
use bbdown_core::{BiliClient, ClientConfig, PopularVideoQuery};

async fn read_popular() -> bbdown_core::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let page = client
        .popular_videos(PopularVideoQuery::new().with_page(2).with_page_size(10))
        .await?;

    println!("请求第 {} 页（每页 {} 条）", page.requested_page, page.requested_page_size);
    for item in &page.items {
        println!("{} {} {:?}", item.aid, item.title, item.bvid);
    }
    if let Some(next_page) = page.next_page {
        println!("请显式请求第 {next_page} 页");
    }
    Ok(())
}
```

每次调用通过配置的 `api_base` 向 `/x/web-interface/popular?pn=<page>&ps=<page-size>` 发起一次匿名 GET，
响应上限为 1 MiB，并使用配置的请求超时。请求不跟随重定向。此调用只使用 `api_base` 和配置的超时；不会读取凭据
profile，也不会执行凭据预检、续期、resolver、受限区域或 PGC 配置逻辑。它不会读取或发送凭据、Cookie 或 access key。
配置的服务必须支持此端点、这些查询参数及响应格式。
API 错误会沿用普通 `Result` 错误路径；端点兼容不保证请求成功。

`PopularVideoPage` 暴露请求页码与每页条数、`has_next`、`next_page` 和 `items`。上游响应只包含
`data.list` 和 `data.no_more`，不返回页码或总数。续页由 `no_more` 决定，页码字段保留请求参数。热门列表是动态的，
不同请求之间不共享固定快照，也不保证顺序稳定；API 不会自动请求下一页。

`PopularVideoItem` 暴露正数 `aid`、可选 `bvid`、`title`、可选的 `author`、`author_mid`、`duration_seconds`、
`pub_time`、`cover_url`、`description`、`category_name`、`recommendation_reason` 和 `stats`。可选统计包括播放、
弹幕、评论、收藏、投币、分享和点赞数。如果存在 BVID，会校验格式并检查其解码后的 aid 与条目 `aid` 一致；标识冲突时
拒绝整个响应。缺少 BVID 时不会合成。此 API 不补充详情、不解析 playurl、不请求图片或媒体，也不新增通用
`Input` 分支。如需在现有流程中使用展示条目，请显式构造 `Input::Bvid` 或 `Input::Aid`；这会使用现有直接视频
行为和访问规则，不会携带选中行 PGC 自动识别上下文。

### 全站排行榜 metadata

此 API 包含在 `v0.11.0` 源码版本中。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性。

调用 `BiliClient::ranking_videos` 获取一份有界的全站排行榜响应：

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

每次调用使用配置的 `EndpointConfig.api_base`，并且最多先向 `/x/web-interface/nav` 发起一次匿名 GET，以获取公开的
`wbi_img` 密钥。`code` 为 `0` 或 `-101` 时会接受该响应并提取密钥。随后向
`/x/web-interface/ranking/v2?rid=0&type=all&web_location=333.934` 发起一次 WBI 签名 GET；现有签名器会添加 `wts` 和
`w_rid`。排行榜分区和类型固定。每个请求分别使用配置的超时且不跟随重定向。`RankingVideoOptions.max_response_bytes` 设置一个字节上限，并将同一上限分别应用于每个响应；每个响应都可使用完整上限，不共用合计字节预算。默认值为
1 MiB，并通过 `DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES` 暴露。该值必须大于 0；传入 0 会在发起任何 HTTP 请求前被拒绝。
不带 options 的 `ranking_videos()` 保持 1 MiB 默认值。条目数没有任意上限，所有有效条目均按上游顺序返回。不会引入导航密钥缓存。

调用只使用 API base、超时和响应大小选项；不会读取或发送凭据、Cookie 或 access key。它不会执行凭据续期、设备 Cookie 初始化、ticket 请求、resolver、受限区域或 PGC 初始化。
配置的服务必须支持导航和排行榜两个端点、相应查询参数及响应格式，并能转发签名后的排行榜查询。
API 错误会沿用普通 `Result` 错误路径；端点兼容不保证请求成功。

`RankingVideoPage` 包含可选的 `note` 和 `items`。每个 `RankingVideoItem` 包含一基的 `rank`（按上游响应位置生成）、
`aid`、可选 `bvid`、`title`、可选作者和展示 metadata。缺失、null、空字符串或仅含空白的 BVID 会保持缺失。
另外还包含七种可选计数的 `RankingVideoStats`：播放、弹幕、评论、收藏、投币、分享和点赞。排行榜没有固定时间周期，上游顺序可能在请求间变化；API 不承诺快照或总数，也不提供分页或分类/类型配置。

此 API 只返回 metadata：不会补充详情、解析 playurl、请求图片或媒体、增加通用 `Input` 分支，也不会对选中行做
PGC 自动识别。如需在现有流程中指定条目，请显式构造 `Input::Bvid` 或 `Input::Aid`；后续遵循普通直接视频行为和访问规则。

### 分区视频批次

`0.11.1` 源码版本增加 `BiliClient::category_videos`，作为只发起一次请求的 metadata API。`CategoryVideoQuery::new(rid)` 默认批量大小为 20、解码响应上限为 1 MiB，默认值分别由 `DEFAULT_CATEGORY_VIDEO_BATCH_SIZE` 和 `DEFAULT_CATEGORY_VIDEO_MAX_RESPONSE_BYTES` 提供。RID、批量大小和字节上限都必须为正数，可通过 `with_batch_size` 和 `with_max_response_bytes` 配置。endpoint 为 `/x/web-interface/newlist`，使用请求的 `rid`、固定 `pn=1` 和 `ps` 批量大小。`max_response_bytes` 限制解码后的响应体字节数；`batch_size` 仅作为请求的 `ps` 值，返回条目数可能不同。条目数量没有任意上限。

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

该调用只使用已配置的 API base 和请求超时，不发送凭据、不跟随重定向，也不初始化 PGC metadata 或 resolver 路由。配置的 API base 必须支持精确 endpoint、查询参数和原生 `data.archives` 响应 envelope。有效批次中的所有条目会在解码字节上限内按源顺序保留；必需字段格式错误时整批失败，不会静默跳过。样例中 `archives` 非空时 `page.count` 仍为零，且样例 `pn=2` 未推进条目，因此 API 不提供总数或续页，也不保证稳定排序或最新条目。`CategoryVideoBatch` 暴露 `requested_rid`、`requested_batch_size` 和 `items`。`CategoryVideoItem` 的 `category_id`/`category_name` 对应 `tid`/`tname`，`category_v2_id`/`category_v2_name` 对应 `tidv2`/`tnamev2`；两组字段分别描述条目，不会从请求 `rid` 推导。它不增加 `Input`、选择、详情 hydration、playurl 或下载路径；完整或当前生效的分类体系、动态频道 feed、分页和话题仍属于后续工作，远程配置见下文。

### 离线分区菜单快照

`bbdown_core::category_catalog() -> Result<CategoryCatalog>` 读取内置 JSON，不发起网络请求。它独立于 `BiliClient`、endpoint 配置、凭据、resolver 和请求超时。对应 CLI 为 `bbdown category catalog [--json]`。

```rust,no_run
use bbdown_core::{category_catalog, Result};

fn read_catalog() -> Result<()> {
    let catalog = category_catalog()?;
    println!("{} top-level menu entries", catalog.entries.len());
    Ok(())
}
```

`CategoryCatalog` 包含 `scope`、`captured_at`、`source_url`、`source_asset_url`、`source_asset_sha256` 和 `entries`。每个递归的 `CategoryCatalogEntry` 包含 `name`、`url`、可选 `channel_id`、可选 `sub_channel_id`、可选 `tid` 和 `children`。这些标识应分开处理：导航 ID 不会转换为 `tid`。

内置数据是前端 `channelList` 回退菜单，按源顺序包含 28 个根条目和 114 个嵌套条目。它保留 12 个缺少 `tid` 的条目、重复的 `tid` 17 和 138、出现在两个不同汽车子项中的 `tid=246`，以及混合的 UGC、PGC 和非视频路由；单独的 `sideChannelList` 不包含在内。前端运行时可能由远程 key-value 菜单覆盖此回退数据，本 API 不获取该菜单。它不是完整或当前的分类体系，没有 UGC/PGC 类型标记，也不能证明每个 `tid` 都适用于旧视频列表 endpoint。`source_url` 为 `https://www.bilibili.com/c/douga/`；`source_asset_url` 为 `https://s1.hdslb.com/bfs/static/shanks/channel/assets/index-bedd2c00.js`，其 `source_asset_sha256=e9a6380a51acb054d8728db716a10a13818371a7834ba5f4f53a4b7872cfcbcb`。`captured_at` 是 asset 获取时间（`2026-10-22T22:32:44.646206Z`），不是上游修订版本。URL 会规范为 HTTPS，并移除仅用于追踪的 `visit_id` 参数，同时保留菜单路径、功能性查询参数和功能性 URL fragment。

CLI JSON 输出包含所有字段和来源信息；人类可读输出将子项归于父项，并把导航 ID 与 `tid` 分开显示。此 API 不做 ID 转换、通用 URL 解析、内容枚举或视频列表请求。只有调用方明确选择 RID 后，才向 `category list` 传入该值。下文的实时 API 只获取远程配置；完整或当前生效的分类体系、动态频道 feed、分页和话题页仍属于后续工作。

### 实时频道菜单配置

`BiliClient::channel_menu(&ChannelMenuOptions) -> Result<ChannelMenu>` 通过已配置的 `api_base`，向 `/x/kv-frontend/namespace/data?appKey=333.1339&nscode=10` 发起一次匿名 GET，使用已配置的请求超时以读取配置 metadata，且不跟随重定向。请求发送已配置的匿名 `User-Agent`、`Accept: application/json` 和固定的 `Referer: https://www.bilibili.com/`，不会发送 Cookie 或 access key；CLI 实时模式要求正数超时。它不加载凭据、PGC metadata、resolver 或受限区域代理配置。

`ChannelMenuOptions` 默认采用 `DEFAULT_CHANNEL_MENU_MAX_RESPONSE_BYTES`（1 MiB）；`with_max_response_bytes(usize)` 设置一个正数上限，值为零时 `channel_menu` 会在 HTTP 请求前拒绝。同一上限同时限制解码后的 HTTP 响应字节数，以及所选记录编码字节与每个生成的根节点 key 的 UTF-8 字节数之累计值；重复 key 的每次引用都会在展开前重复计入字节总量。不设任意条目数量上限，也不承诺字面意义上的堆内存字节上限；较大的配置可调高同一个上限。来源错误会明确返回，不会回退到内置离线目录。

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

响应包含 `scope=remote_channel_menu_config`、可选且不解释的 `version_id` 和 `app_version_id`，以及按来源顺序排列的 `entries`。endpoint 的 `data.data` 对象包含扁平化的 `channel_list.*` 键，其值为 JSON 字符串；解析后的 `sort` 数组决定输出顺序。缺失或格式错误的必需排序值或引用记录会明确报错。递归的 `ChannelMenuEntry` 包含可选根 KV `key`、`name`、`url`、`route`、可选 `channel_id`、`sub_channel_id`、`tid`、`season_type`、原始数值 `enable_sub` 和 `children`。根 key 与 route 和数字 ID 独立；子项没有根 key。明确为零的 TID、重复条目和 `enable_sub=0` 的配置子项都会保留。空 URL 是有效数据；协议相对 URL 会规范为 HTTPS，同时保留查询参数和功能性 URL fragment。空配置数组会成功返回零条目的菜单。

endpoint 返回远程配置，不是网站实际生效或可见的菜单。网站可能执行运行时选择、使用侧边菜单组或未排序配置，这些不由此 API 解析。它不意味着 TID/RID 映射，不推断 UGC 或 PGC 类型，不枚举内容、不创建 feed 或页面、不 hydration 条目，也不访问 playurl/媒体。现有离线 `category_catalog()` 命令和 API 保持不变，二者路径相互独立。

### PGC 时间表 metadata

此 API 包含在 `v0.11.0` 源码版本中。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性。

调用 `BiliClient::pgc_timetable`，为 `PgcTimetableKind::Anime` 或
`PgcTimetableKind::Guochuang` 获取一份上游时间表响应：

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

方法通过配置的 `pgc_base` 向 `/pgc/web/timeline/v2` 发起一次匿名请求，只使用对应的
`season_type` 值（番剧为 `1`，国创为 `4`）。响应上限为 1 MiB、32 个日期组和合计 4096 条原始记录；
超限时会拒绝响应，不会静默截断。请求不会跟随重定向。所选兼容服务必须支持此端点和响应格式。
`PgcWebPlayurlRoute` 只控制 PGC Web playurl 请求。请求不会发送已配置凭据或 Cookie。

选择 `PgcMetadataRoute::ServiceOnly` 时，只有声明 `PgcMetadataCapability::Timetable` 的服务才会接收
时间表请求。客户端会在 HTTP 请求前检查此 capability；`Season` 和 `MediaReview` 不隐含时间表支持。
服务收到相同 endpoint 和 query；请求匿名、不跟随重定向，也不回退到其它服务。解码后的响应上限取
service 限制（默认 8 MiB，或配置的 `with_max_response_bytes` 值）与时间表 1 MiB 上限中的较小值。

`PgcTimetable` 提供 `kind`、`latest` 和 `days`。日期组保留服务端顺序、空组，以及上游
`date`、`date_ts`、`day_of_week` 和 `is_today` 字段。分集保留可选正数 `episode_id`、正数
`season_id`、`title`、`pub_index`、`pub_time`、`pub_ts`、`published`、`delayed`、可选
`delay_index`、可选 `delay_reason` 和可选 `cover_url` 字段。`latest` 保持为上游单独区块，
不会推断其新旧语义。日期和发布时间字符串是服务端标签；此 API 不会转换为本地时区。端点返回服务端定义的窗口，
没有日期范围或分页选项。

这是 metadata API，不会新增 `Input` 变体或集合下载路径。若存在 `episode_id`，可将其作为
`Input::Episode(id)` 用于现有 metadata、规划、播放或下载操作，并遵循这些操作原有的访问条件。
缺少分集 ID 的行会保留 season ID，但不会合成分集 ID。`published: false` 不代表可以播放。
电影与电视剧分类索引 metadata 可通过下方独立 API 获取。

### PGC 电影与电视剧索引 metadata

这些 API 包含在 `v0.11.0` 源码版本中。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性。

使用 `BiliClient::pgc_index(PgcIndexQuery)` 获取一页电影或电视剧 metadata，使用
`BiliClient::pgc_index_conditions(PgcIndexKind)` 获取相应类别的筛选与排序选项。
`PgcIndexQuery::new(kind)` 选择类别，并默认页码 1、每页 20 条、播放量降序。可用 `with_page`、`with_page_size`、
`with_order`、`with_sort` 和 `with_filters` 配置查询。电影排序支持播放量、更新时间、上映日期和评分；电视剧支持播放量、更新时间、弹幕、追番和评分。
评分只支持降序；每页大小为 1–20。发送请求前会校验查询；筛选字符串必须非空、不含控制字符，且不超过 256 个 UTF-8 字节。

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

Conditions 会按源顺序保留不透明的 `field`、`keyword` 和展示用 `name` 字符串。筛选时请使用对应类别返回的原样 `keyword`；
不要推断跨类别 ID，也不要把上映日期筛选值解析成年份，因为上游可能提供区间。conditions 响应最多包含 32 个筛选组、合计 4096 个筛选值和 64 个排序选项。列表请求只获取指定结果页，不会自动读取
conditions、自动翻页、解析 season 详情或下载媒体。`PgcIndexPage` 报告服务端实际页码与每页大小、`total`、`has_next`，并在有更多结果时按实际页码计算 `next_page`；调用方需显式发起后续请求。`PgcIndexItem` 包含正数 `season_id`、可选 `media_id` 和 `first_episode_id`、标题，以及可选副标题、封面、
`index_show`、完结状态、评分、排序文案和 season 状态。`first_episode_id` 是上游第一集，不是最新一集；缺失 ID 不会合成。

每次 API 调用都会通过配置的 `pgc_base` 向对应的 `/pgc/season/index/result` 或
`/pgc/season/index/condition` 端点发起一次匿名请求。所选服务必须支持对应端点及响应格式。请求不会加载凭据 profile 或发送已配置
credentials、Cookie；不会跟随重定向，使用配置的 timeout，JSON 响应上限为 1 MiB。`PgcWebPlayurlRoute` 只控制 PGC Web playurl；
索引 metadata 默认使用配置的 PGC base，只有调用方显式选择带 `Index` capability 的 `PgcMetadataRoute::ServiceOnly` 才会改用 metadata service。
列表只提供 metadata：`ss<ID>` 或 `md<ID>` 仍须通过现有 season 解析流程并显式选择分集；`latest` 保留其正片语义。
已存在的精确分集 ID 可使用现有 `ep<ID>` 流程。不会增加通用 input、自动 hydration 或下载路径。

选择 `PgcMetadataRoute::ServiceOnly` 时，只有服务声明独立的 `PgcMetadataCapability::Index`，两个索引 API 才会使用该服务。
它覆盖电影和电视剧类别的 `/pgc/season/index/result` 与 `/pgc/season/index/condition`。列表请求保留现有 type、season type、
order、sort、page、page size 和可选筛选参数；筛选条件请求保留 type 与 season type。默认 `Configured` 路由不变。
Service-only 请求为匿名请求，不跟随重定向，也不会回退到 `pgc_base` 或代理。解码响应上限取 service 限制
（默认 8 MiB，或 `with_max_response_bytes` 设置值）与索引现有 1 MiB 上限中的较小值。

### 按能力声明的 PGC metadata service

`PgcMetadataRoute` 独立控制国内 PGC 分集/season hydration、media-review、时间表与电影/电视剧索引 metadata。默认的
`Configured` 会保留现有 `EndpointConfig::pgc_base` 行为。只有在调用方选定兼容的本地或私有服务，
并确认其实际支持哪些 endpoint 时，才使用 `ServiceOnly(service)`：

| Capability | Endpoint | 查询范围 |
| --- | --- | --- |
| `PgcMetadataCapability::Season` | `/pgc/view/web/season` | 国内 `ep<ID>`、`ss<ID>` 解析，以及 `md<ID>` 的 season 步骤 |
| `PgcMetadataCapability::MediaReview` | `/pgc/review/user` | 国内 `md<ID>` 解析中的 media-review 步骤 |
| `PgcMetadataCapability::Timetable` | `/pgc/web/timeline/v2` | 番剧与国创时间表 metadata |
| `PgcMetadataCapability::Index` | `/pgc/season/index/result`、`/pgc/season/index/condition` | 电影/电视剧列表和筛选/排序 metadata |

Index service 必须保留两个 endpoint 原生的 `data` 响应封套。Season、MediaReview 和 Timetable 路由沿用既有的
`result` 封套；每条路由只解析其对应封套，并忽略无关 payload 字段。

至少需要声明一个 capability。`ep<ID>` 和 `ss<ID>` 需要 `Season`。`md<ID>` 需要同时声明 `Season` 和
`MediaReview`；客户端会在首次 HTTP 请求前检查两者。`BiliClient::pgc_timetable` 需要 `Timetable`；`pgc_index` 和
`pgc_index_conditions` 需要 `Index`。Capability 彼此独立：`Season` 与 `MediaReview` 不会隐含 listing capability，
`Timetable` 与 `Index` 也不会互相隐含。若未声明所需 capability，调用会在发请求前返回对应 endpoint 的 capability 错误。Service-only 路由不会回退到
`pgc_base`、官方服务、受限区域代理或其它 endpoint。`PgcWebPlayurlRoute` 仍只控制 Web playurl。
只要服务 payload 兼容，这项配置只改变 metadata 请求的路由，现有解析、分集顺序、分组和 `Latest` 选择语义保持不变。

此路由不覆盖普通视频搜索、PUGV、Intl PGC、playurl 或媒体；这些仍沿用各自的 endpoint
配置与行为。仅配置 base URL 并不能证明服务支持这些路由或响应结构，声明 capability 前应确认所选服务确实实现
对应 endpoint。Base 必须是带主机名的绝对 HTTP(S) URL，且不能带 userinfo、query 或 fragment。crate 不提供或验证兼容的公共服务。

服务以匿名方式请求：不转发配置的 Cookie、access key 或其它凭据，不跟随重定向，也不调用代理回退。
endpoint 路径会追加到经过校验的 HTTP(S) base URL，并保留 base 中的路径前缀。每份解码后的响应正文默认独立限制为
8 MiB；`md<ID>` 的 review 与 season 响应分别可使用完整上限。时间表和索引响应取 service 限制与各自现有 1 MiB 上限中的较小值。
`with_max_response_bytes` 只接受正数限制。

CLI live harness 在 `live-e2e.pgc-metadata.samples.example.json` 中包含匿名的分集、season 和 media
`info` 样例。该 fixture 通过 CLI 和 core routing 展示所需 capability 与 season/group 断言；它不覆盖独立
embedding 应用集成、playurl 或媒体访问。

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

CLI 必须同时提供 `--pgc-metadata-service-base` 和
`--pgc-metadata-service-capabilities`。Capability 使用逗号分隔值 `season`、`media-review`、`timetable` 与 `index`；可选的
`--pgc-metadata-service-max-response-bytes` 必须为正数，且只有提供这组 service 参数时才能使用：

```bash
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities season,media-review \
  --pgc-metadata-service-max-response-bytes 4194304 info md22718131 --json

bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type anime --json

bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index list --type movie --page 1 --page-size 2 --order play --json
```

原有的 `--pgc-base` / `BBDOWN_PGC_BASE` 仍用于 `Configured` metadata 路由；新的 CLI 参数对声明的 capability
显式选择 service-only 路由。

### 有界动态元数据分页

通过 `BiliClient::resolve_metadata_page(input, options)`，可从 `Input::FollowingFeed` 或
`Input::SpaceDynamic(mid)` 获取显式受限的候选窗口。其它输入类型会在发送请求前被拒绝。
现有 `resolve` / `resolve_input` 和 CLI 信息查询保留全量集合语义；`Selection::Page(n)`
仍表示选择结果中的第 n 个条目。

`MetadataPageOptions` 提供三个独立、非零的单次调用预算：

| 选项 | 默认值 | 最大值 | 消耗预算的操作 |
| --- | ---: | ---: | --- |
| `max_items` | 100 | 4096 | 返回有效且按 `(aid, cid)` 去重的视频分 P |
| `max_source_items` | 100 | 4096 | 检查动态记录，包括无效、非视频和重复记录 |
| `max_requests` | 10 | 512 | 尝试设备 Cookie 初始化、nav、动态页和视频详情 API 请求，包括失败的尝试 |

请求预算耗尽后，操作会在发起下一次请求前停止。只有配置了非空 Web cookie 时才会使用此
初始化流程。匿名 Space feed 会跳过 SPI；本次调用中的第一个新 feed 仍需要 nav 和 feed。
如果非空配置 Cookie 的 `buvid3` 或 `buvid4` 值缺少、为空或仅含空白字符，且即将请求新的
`SpaceDynamic` feed、客户端内存中又没有匹配的初始化缓存，客户端才会向配置的 API base 的
`/x/frontend/finger/spi` 发起匿名请求。
它会验证服务器返回的 `data.b_3` 和 `data.b_4`。Space feed 使用临时 Cookie header：移除空值
或仅含空白字符的设备 Cookie pair，并为没有非空配置值的名称追加服务器返回值。已有的非空
值会保留。如果两个名称都已有非空值，即使存在空值重复项，也只从临时 header 移除空 pair，
无需 SPI。此过程不会修改原始配置 Cookie 或 `Credentials`。验证通过的服务器值缓存在客户端
内存中供克隆客户端共享；缓存键是原始 Cookie、API base 和 user agent 的私有摘要。不会本地
生成这些值，也不会写入 credential store。
`FollowingFeed` 和其它输入不使用该初始化流程。初始化失败会返回错误，不会继续请求动态
feed。相同的缺失 Cookie 初始化也适用于现有完整 SpaceDynamic resolver，并发生在 WBI nav
请求之前；Following 和无关路径保持现有行为。

初始化请求同样消耗 `max_requests`，nav、动态页和视频详情请求也计入预算。每次
`resolve_metadata_page` 调用最多获取一次 WBI key，并供本次调用后续 Space feed 复用。
游标不保存该 key，因此每次调用中第一个新的 Space feed 都需要一个 nav 和一个 feed 请求。
如果非空配置 Cookie 的设备值缺少、为空或仅含空白字符，且初始化缓存未命中，第一个新 feed 还需要
一个 SPI 请求，共需三个额度。冷初始化时额度少于三个，会以 `RequestLimit` 停止，不会联系
SPI、nav 或动态 feed。如果初始化已缓存（或两个设备名称都已有非空配置值），该调用的第一个新
feed 需要两个额度用于 nav 和 feed。同一次调用中的后续 feed 每个只需一个额度，因为 nav key
和成功初始化已可复用。消费缓冲条目和待用的视频详情请求时，在需要新 Space feed 之前
无需初始化、nav 或 feed。关注动态不需要 WBI 查询。视频详情查询提供 cid，并展开多 P 视频。
如果本次调用没有覆盖所需请求组的额度，会在发出该组请求前以 `RequestLimit` 停止。
此操作只获取元数据，禁止自动重定向，不请求 tags、playurl 或媒体。请求计数统计 API 调用
尝试，不统计传输握手或协议重传。每份 JSON 响应有 1 MiB 字节上限，并在读取响应体时
执行限制。相同的缺失 Cookie 初始化也适用于现有完整 SpaceDynamic resolver，并发生在
WBI nav 请求之前；Following 和无关路径保持现有行为。

`MetadataPage` 返回不含全量 `items` 字段的集合摘要、有界的 `items`、`requests_used`、
`source_items_examined`、`stop_reason` 和 `next_cursor`。`MetadataStopReason` 区分
`ItemLimit`、`SourceItemLimit`、`RequestLimit` 和 `End`。空页仍可能携带续页游标，表示
预算触发了停止，不代表源列表已耗尽。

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

`MetadataCursor` 是可克隆、内部字段不公开的内存续页游标。它保存尚未消费的记录和视频
分 P，静态测试数据续页时不会丢掉批次或视频的剩余部分，也无需重复请求已经缓冲的分 P。
游标绑定输入、规范化 API 端点，以及私有的 cookie 上下文摘要；更换来源或认证上下文
会在网络请求前被拒绝。它不保存原始凭据、WBI key 或签名 URL，调试输出会隐藏内部状态，
也不提供序列化持久化格式。每次续页调用会重新获得预算；调用方还应限制整个候选窗口
使用的调用次数。没有新的 Space feed 请求时，缓冲记录和待用视频详情不会触发设备 Cookie
初始化、nav 或 feed。若某次续页需要新的 Space feed，该次调用必须重新获取 nav，因为游标
不保留 WBI key；该调用后续的 feed 可复用本地 key。该次调用的首个新 feed 需要 nav 和
feed；如果设备初始化仍是冷缓存，还需要 SPI。使用热初始化缓存（或 Cookie 中两个设备名称都
有非空值）的客户端需要两个额度；冷初始化需要三个额度，并会在请求 SPI、nav 或 feed 前检查
完整预算。同一次调用后续的 feed 各需一个额度。由缓冲游标状态恢复的视频详情请求只需
自身预算，不会重复请求 nav 或 feed。

上游动态接口没有稳定的快照 token，因此明确返回 `MetadataConsistency::BestEffort`：
源列表变化时可能遗漏或重排结果。重复、循环或缺失的续页 offset 会明确报错，不会无界
重试。响应和游标状态也有固定上限，超限会报错，不会静默丢弃记录：最多缓冲 4096 条
源记录、4096 个展开后的视频分 P、4096 个已见条目身份，以及 128 个上游 offset。
展开的分 P 会从一份缓冲的视频详情按需生成。返回条目的 UTF-8 字符串载荷总计不得超过
4 MiB，超限会报错，不会截断。

```mermaid
flowchart TD
    A[验证输入和游标] --> B[消费已缓冲记录与视频分P]
    B --> C{需要上游元数据？}
    C -->|需要| D{下一次源请求是否为 Space feed？}
    D -->|否| E{能否预留所需 Following feed 或 view 请求？}
    E -->|能| F[请求 Following feed 或视频详情]
    E -->|否| J[返回 RequestLimit，停止下一次请求]
    D -->|是| G{能否预留所需 SPI、本次调用未获取的 nav 和 feed？}
    G -->|能| H[必要时请求 SPI；必要时请求 nav；然后请求 feed]
    G -->|否| J
    F --> I[读取有界 JSON 并筛选记录]
    H --> I
    I --> B
    C -->|额度耗尽或源结束| K[返回条目、用量、停止原因和游标]
```

此 API 于 `bbdown-core` `0.10.0` 引入；`0.9.0` 不包含此 API。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性，或使用匹配的源码检出或本地 path dependency。认证 actual-core 端到端检查使用
原始已存 Cookie，由库自动初始化。首次调用用 3 个请求额度，在视频详情前停止；续页用
2 个请求返回 2 条视频元数据，合计 5 个请求、检查 3 条源记录。这验证了元数据初始化、
请求计数和续页。续页消费了缓冲的源记录并请求其视频详情，没有请求新的动态 feed，因此
无需重复 nav；完整 V2 consumer 规划与播放仍需独立验收。

推荐输入使用 WEB 首页推荐端点。它支持 `recommendations`、`recommendation`、`recommend`
shorthand 和 B 站首页 URL。当前实现会输出普通视频 `av` 卡片；非视频推荐卡片会被跳过，
显式 index selection 需要时会在安全上限内继续请求后续 `fresh_idx` 刷新批次来覆盖过滤后
的普通视频卡片。

单视频相关推荐可通过 `resolve_input` 使用 `related:<video>`，其中 `<video>` 可以是数字 aid、
`av`/`BV` 标识或 B 站官方桌面站/移动站视频 URL（包括 `https://m.bilibili.com/video/...`）。
对应的 typed input 是
`Input::RelatedRecommendations(aid)`；`BiliClient::resolve_related_recommendations(aid,
selection)` 则是直接调用的公共 API，返回 `VideoCollectionResolution`。相关推荐端点只返回
一批有限结果：不会翻页、递归请求相关推荐，也不会读取源视频 metadata。解析器保留上游顺
序，过滤源视频、无效条目和 OGV 条目，并按 aid 去重。不传 selection 或使用
`Selection::All` 会返回整批结果，`Selection::Latest` 选择第一条，page/index/range 使用这
批列表中的 1-based 序号。默认或 all 选择允许空结果。`Current` 和 `Episode` 会在请求端点
前被拒绝。调用会复用普通 web API client 配置，也可能发送已配置的 cookie；匿名请求可能被
上游限制。API 错误沿用正常 `Result` 错误返回路径，不需增加 client 配置。
此功能于 `bbdown-core` `0.10.0` 引入；`0.9.0` 不包含此功能。请查看[crates.io](https://crates.io/crates/bbdown-core)了解 package 可用性，或使用匹配的源码检出或本地 path dependency。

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

观看历史输入使用 WEB history cursor 端点，因此需要在 `ClientConfig::credentials` 中提供
cookie。当前 history collection 只输出普通视频 `archive` 记录，这些记录可以映射回普通视
频 planning 路径；PGC、直播或专栏等其它 history business 类型会被跳过，直到这些条目形态
有专门的 collection planning 支持。

稍后再看输入使用 WEB toview 端点，因此也需要在 `ClientConfig::credentials` 中提供
cookie。它支持 `watchlater`、`watch-later`、`watch_later`、`later`、`toview` 和
`https://www.bilibili.com/watchlater`、`https://www.bilibili.com/list/watchlater`，并输出该
账号稍后再看列表中的普通视频。

关注输入使用 WEB dynamic feed 端点，因此同样需要在 `ClientConfig::credentials` 中提供
cookie。它支持 `following` shorthand 和动态首页 URL。空间动态输入支持
`https://space.bilibili.com/<mid>/dynamic`。动态 feed 输入目前只输出普通视频 archive 卡
片，并跳过非视频卡片。

当前 collection 输入保留既有的 `ResolvedContent::Collection` JSON 和 Rust surface。内部现
在使用 shared feed/list selection 层，因此嵌入方可以在收藏夹、空间投稿、合集、系列、首
页推荐、观看历史、稍后再看、关注 feed 和空间动态 feed 上使用相同的 index、range、latest
和空列表语义。

普通视频可以通过显式的
`BiliClient::resolve_video_collection_membership("BV...")` 查询所属 UGC 合集/系列。视频没有
`ugc_season` 时返回 `None`，否则返回包含合集/系列类型、稳定 ID、UP 主 MID 和详情元数据的
`UgcCollectionReference`。这个查询不会改变普通 `Input::Bvid` 的解析或下载规划语义。可以把
reference 传给 `BiliClient::resolve_video_collection`，复用已有的带 UP 主范围的分页合集解析器，
得到 `VideoCollectionResolution`；解析器会使用空间合集/系列端点，不会以视频详情中内嵌的
episode 列表替代分页结果。调用这个 API 前需要先把 B23 短链接展开成最终 BV。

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

同一个 index selection 类型也适用于普通视频分 P 和 season 分集序号。CLI parser 接受等价
字符串，例如 `1`、`page:1`、`1,3-5` 和 `page:2-4,7`。`Selection::Episode(epid)` 仍表示
精确 PGC episode id。

国内 PGC 的 `SeasonMetadata` 会公开按顺序排列的 `episode_groups`。`kind` 为 `Main` 或
`Section`；`source_id` 是规范化为字符串的可选上游 id，`title` 是可选的上游标题。
main 组的 id 和标题取自上游提供的 `positive` 对象，各 section 的元数据则取自对应的 `section` 条目。
`episode_positions` 是 `SeasonMetadata.episodes` 中的零基位置，不是 episode id 或面向用户的分集序号。
请保留分组顺序，包括空 section 和重复标题，并通过 `.get(position)` 读取，避免元数据稀疏或未来变化时
发生 panic。即使 selection 只解析部分分集，完整 metadata 结果仍会保留全部分组。本次 intl 和 PUGV
season 仍保持平铺行为。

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

缺少 `episode_groups` 字段的旧版 JSON 会反序列化为空列表。使用 struct literal 构造
`SeasonMetadata` 的 Rust 调用方需要提供新字段；建议消费 API 返回的 metadata，而不是自行构造输出模型。

除非显式选择上面的按能力声明 service-only 路由，否则 PGC season 与 review metadata 会继续使用配置的 PGC base
访问 `/pgc/view/web/season` 和 `/pgc/review/user`。`PgcWebPlayurlRoute` 只适用于 Web playurl，不会路由
metadata。crate 不提供公共 gateway 或 metadata 自动回退。

下载规划会把选中的集合条目映射回普通视频条目，因此下游下载执行、归档重复检查、stream
selection、封面、字幕和弹幕旁路文件仍使用与普通视频下载相同的 API。因为 `DownloadPlan`
不暴露 collection metadata，规划阶段可以只抓取选中的批量条目集合。PUGV/cheese 分集输入
会解析为 season；当 API 报告还有更多 episode 页时会继续跟进分页，并通过
`StreamSource::PugvWeb` 规划。

## 凭据

嵌入项目可以使用 `CredentialStore`，也可以从自己的存储注入凭据。不要记录原始凭据值。
`Credentials` 的 debug 输出会脱敏，但应用日志仍应把凭据视为密钥。
默认的 `CredentialStore::load()` 和 `CredentialStore::save()` 会保留旧的单 profile JSON
文件形态。嵌入项目需要多个账号时，可以使用 `CredentialProfiles` 以及
`load_profiles`/`save_profiles`、`load_profile`/`save_profile` helper。旧扁平文件通过
profile API 读取时会表现为 `default` profile；保存命名 profile 时，会把 store 迁移到
versioned profile document，同时保留默认凭据。
`CredentialProfileSelection` 和 selected-profile store helper 提供与 CLI 相同的默认
profile / 命名 profile 路由语义，因此嵌入方可以绑定用户选择的账号，而不必重复实现迁移行为。
应用需要持久切换账号时，可以使用 `CredentialStore::set_default_profile(profile)`；它接受已存在
profile，也允许把当前默认 profile 作为 no-op。只想让单次请求覆盖所选账号时，继续使用
`CredentialProfileSelection::named(profile)`。
做增量更新时，优先使用 `CredentialStore::update_profile`、
`CredentialStore::update_selected_profile` 或 `CredentialStore::update_profiles`，不要先
`load_profiles` 再把整个旧快照 `save_profiles` 回去。这些 helper 会获取每个 store 的协作锁，
重新读取磁盘上的最新 profile document，只应用指定 mutation，然后写回私有文件，因此不会用
旧快照覆盖其它 profile 或另一个 `bbdown` 进程刚更新的 provider refresh secret。可以确认 owner
进程已退出的 stale lock file，以及旧式没有 owner-pid metadata 的 lock，会在一个较短恢复窗口后
自动接管；仍在运行或无法确认是否退出的 owner 不会被接管。每次写入都会在临时文件写入完成后、真正替换 credential
file 前，校验自己的 lock token 仍然有效；lock 获取和 stale reclaim 会用同一个 companion guard
串行化，释放 lock 前也会校验同一个 token。CLI 的自动
access-key refresh 保存路径还会先验证当前选择的 profile name 是否仍匹配本次请求的 profile，
且该 profile 是否仍匹配本次请求使用的旧 access key、access-key provider metadata、refresh
token、refresh provider 和 keypair；如果不匹配，就保持当前 store 不变。
profile document 也可以通过 `CredentialProfileMetadata` 和 `CredentialLifecycleMetadata`
携带可选 lifecycle metadata。该 metadata 会记录来源、检查时间/过期时间戳，以及是否曾有
refresh token，但不会在 metadata map 中保存原始 refresh token 值。旧 flat store 仍保持原形
态；空 metadata 在序列化 profile document 时会被省略，未知或 malformed 的可选 metadata
会在加载时被忽略，自动续期仍然属于独立策略层。
嵌入服务器需要将登录或续期绑定到同一账号时，可调用
`BiliClient::credential_account_identity(CredentialKind::Cookie)`，或选择
`AccessKey`/`TvAccessKey` 类型。成功结果包含凭据类型及官方 Web 或签名 OAuth 端点验证的
正数 `account_id`。它与健康检查不同：未登录、身份缺失、格式错误或被拒绝都会返回错误；
健康检查成功本身不证明账号身份。响应体限制为 64 KiB，OAuth 检查不转发 Web cookie，
debug/error 输出不包含凭据或账号 ID。调用方应将身份留在服务器，并在替换 profile 前比较；
库不会代替调用方授权回调或保存凭据。
已知通用 access key 的签发 keypair（用于请求签名的应用密钥对）时，可调用
`BiliClient::access_key_account_identity_with_keypair(AccessKeyIdentityKeypair::Android)`，
并选择实际的 `IntlBstar`、`BiliTv`、`Android` 或 `AndroidB`。该方法只使用指定 keypair
检查一次，而且始终读取 `Credentials::access_key`；即便选择 `BiliTv`，也不读取 TV key。
BiliTv 签名使用 `EndpointConfig::tv_passport_poll_base`，默认兼容探测回退到该 keypair
时也遵循该配置。若 TV 地址仍为默认值且只有 `passport_base` 被修改，则与现有 BiliTv
刷新路由一样使用主地址。其它通用 keypair 使用 `passport_base`。BiliTv 检查失败时不会
将该 keypair 的请求改发到其它地址；默认兼容方法只会在下述拒绝码出现时尝试下一组
keypair。
默认通用身份方法兼容缺少签发信息的旧 key：只在 API 返回 `-663` 或 `-3` 后，按上述
顺序尝试最多四组 keypair，所有尝试共享 `ClientConfig::request_timeout` 的总预算。
其它 API 拒绝、网络失败、响应过大或格式异常，以及缺失或非正数账号 ID 都立即终止。
provider 名称或 refresh-keypair 元数据本身不能证明当前 key 的实际签发者。Cookie 与 TV
身份检查仍使用各自独立的凭据和原有请求路径，健康检查行为也保持不变。
这些新增 API 从已发布的 `0.8.0` 版本开始提供，`0.7.0` crate 不提供。
对于二维码登录，如果下游应用需要稳定的可序列化扫码 URL 和 `qr_payload`，可以把
`QrLoginTicket` 转换成 `QrLoginTicketOutput`；当前 WEB 和 TV 登录流程会直接使用扫码 URL
作为 QR payload。兼容方法 `poll_web_qr_login` / `poll_tv_qr_login` 会返回
`QrLoginState::Succeeded { credentials: Credentials }`。当存储层需要 refresh metadata 时，调用
`poll_web_qr_login_credentials` / `poll_tv_qr_login_credentials` 获取
`QrLoginCredentials`，其中包含运行时 `Credentials` 和可选 refresh metadata。自行管理存储的嵌入方应把运行时
credential 与 refresh token 分开持久化：WEB refresh token 使用
`CredentialProfileSecrets::set_cookie(CredentialRefreshSecret::default().with_refresh_token(...))`
保存，TV refresh token 使用 `set_tv_access_key(...)` 保存；lifecycle metadata 只记录
`refresh_token_present`，以及从 `expires_in` 派生出的过期时间。
对于通用 access-key 授权，`AccessKeyLoginConfig::biliplus(callback_origin)` 会构造
BiliPlus/BALH-compatible browser handoff URL；`AccessKeyLoginTicketOutput::qr_payload` 可以
直接渲染成二维码。parser 接受历史 `balh-login-credentials:` message shape，payload 可以是
JSON，也可以是 URL/query callback；返回的 `AccessKeyLoginCredentials` 包含通用
`access_key` 以及可选的 refresh/expiration metadata。调用 `credentials()` 只会把通用
access key 转成现有 `Credentials` model，因此自行管理存储的嵌入应用需要显式保存来自
`oauth_expires_at`、`expires_at`、`expires_in` 和 `refresh_token` 的 lifecycle metadata。
refresh secret 应与运行时 `Credentials` 分开保存：使用 `CredentialProfileSecrets`，在产出当前
access key 的 provider 下保存 `AccessKeyProviderSecret`。CLI 会把 BiliPlus/BALH callback
写入 `balh_biliplus` provider，并把 refresh provider 标记为 `bilibili_main_oauth2`、keypair
family 标记为 `bili_tv`。CLI 登录路径会把 lifecycle metadata 记录到当前选择的 credential
profile：绝对 expiry 字段会直接保存，相对 `expires_in` 会按获取时间换算，refresh token 只记录
是否存在，不会把 token 值复制进 lifecycle metadata。
在 browser `postMessage` flow 中，应优先使用
`AccessKeyLoginTicketOutput::credentials_from_message(event_origin, data)`，让 sender origin
先按 ticket 的可信 auth origin 或 callback origin 校验后再解析。只有当嵌入应用已经自行验证
message provenance 时，才直接使用 raw `AccessKeyLoginCredentials::from_balh_*` parser。
access-key lifecycle orchestration 可以在加载
`CredentialProfiles::profile_lifecycle_status(...)` 后调用
`AccessKeyRenewalDecision::from_profile_status(profile_status, force_reauthorization)`。`NoAction`
decision 表示当前所选 profile 的 access-key metadata 在调用方 policy 下仍是 fresh；
`Reauthorize` 表示 UI 应先尝试 provider-specific refresh，或渲染新的
`AccessKeyLoginTicketOutput` 并收集下一次 BALH callback。decision 中的
`automatic_refresh_readiness` 是刻意显式的：`metadata_only_refresh_token` 表示上一次
callback 在 provider secret 保存能力出现前报告过 refresh token；`ready` 表示当前所选 profile
有 provider-scoped refresh secret、refresh provider，以及该 provider 进行网络 refresh 所需的
keypair。嵌入方可以用已保存的 access key 和匹配的 `AccessKeyProviderSecret` 构造
`AccessKeyRefreshRequest`，再调用 `BiliClient::refresh_access_key(...)`。client 支持通过
`EndpointConfig::passport_base` 进行 Bilibili main OAuth2 refresh，也支持通过
`EndpointConfig::intl_passport_base` 进行 BiliIntl OAuth2 refresh；`bili_tv` main-provider
keypair 会路由到 TV OAuth refresh path。成功后会返回新的 `AccessKeyLoginCredentials`，
调用方可以复用与首次 access-key login 相同的 lifecycle/secret
持久化路径。网络或 API refresh 失败应视为 non-destructive：保留旧 credential，并在策略需要
用户介入时回退到重新授权 UI。
WEB cookie 和 TV token refresh 是独立 primitive，因为它们不是 provider-scoped generic access
key。嵌入方可以用已保存 cookie 和对应 refresh token 构造 `WebCookieRefreshRequest`，再调用
`BiliClient::refresh_web_cookie(...)`；client 会检查
`/x/passport-login/web/cookie/info`，派生 RSA-OAEP/SHA-256
`correspond/1/{path}` challenge，从
`EndpointConfig::web_base` 提取 `refresh_csrf`，调用 cookie refresh endpoint，合并
`Set-Cookie` header，并确认旧 refresh token。如果 Bilibili 表示现有 cookie 暂时不需要
refresh，返回的 `WebCookieRefreshCredentials::refreshed` 会是 `false`；嵌入方应把它当成
no-op，而不是重写 credential 或 acquisition metadata，但记录新的 checked timestamp 有助于后续
preflight 决策。用已保存 TV token 和 refresh token 构造
`TvAccessKeyRefreshRequest` 后调用 `BiliClient::refresh_tv_access_key(...)`；它会走 TV OAuth
refresh endpoint；配置了 TV passport 覆盖时会使用 `EndpointConfig::tv_passport_poll_base`，
否则保留 main `EndpointConfig::passport_base` 以兼容现有 main OAuth refresh 部署。它会返回
带运行时 `tv_access_key`、可选 refresh token 和过期 metadata 的
`TvAccessKeyLoginCredentials`。这些 refresh 调用不会修改存储；嵌入方应在确认请求仍匹配当前
选择账号后，再保存返回的 credential、lifecycle metadata 和 `CredentialRefreshSecret`。
当嵌入项目需要在决定提示登录、导入 token 或继续匿名请求前做脱敏诊断时，可以调用
`BiliClient::check_credential_health()`。报告会分别包含 WEB cookie、通用 `access_key` 和
TV `tv_access_key` 的 probe；`kind` 表示凭据槽位，`scope` 表示实际检查的消费场景。通用
`access_key` probe 当前只覆盖 intl/Bstar OAuth-info scope，因此如果下游需要 APP gRPC 或
proxy-specific assurance，应把它作为单独策略判断。probe message 在序列化前会先脱敏。使用
`CredentialHealthReport::summary()` 可以得到适合 JSON/UI 展示的汇总状态；当 UI 或 preflight
policy 只需要某一个检查时，使用 `CredentialHealthReport::probe(kind, scope)`。
profile document 也可以在不发网络请求的情况下通过
`CredentialProfiles::profile_lifecycle_status(profile, policy)` 或
`CredentialProfiles::lifecycle_statuses(policy)` 做 lifecycle 评估。`CredentialLifecyclePolicy`
要求调用方显式传入 `now_unix_millis`，方便 embedding app 在 UI、后台任务和测试中得到确定
的 stale/expiring 结果。
plan/download preflight 可以用当前所选 profile 的 lifecycle status 和 media request context
构造 `CredentialPreflightReport`。`CredentialPreflightReport::from_client_context(...)` 是保守
的 client-config 形式；`CredentialPreflightReport::from_media_request_context(...)` 允许
embedding app 对不会使用 PGC proxy fallback 的输入跳过 restricted-area proxy requirement。
当 resolved source 没有 WEB/TV/APP playurl path 时，例如 intl/Bstar 输入只应该检查 intl 通用
`access_key`，请使用 `CredentialPreflightReport::from_media_paths_context(...)`。这些形式都会对齐
client 实际会发送的 credential：WEB playurl 的 cookie 是 optional；TV
playurl 要求 `tv_access_key`；APP playurl 接受 `tv_access_key` 或通用 `access_key` 任一可用，
并按 provider metadata 决定两者都存在时的顺序：Bilibili main/BALH generic key 先于 TV key；
`bili_intl_oauth2` key 和没有 provider metadata 的旧版 profile 会让位给 TV key。stale optional WEB playurl cookie 只会产生 warning，
不会成为 blocker，因此公开视频可以继续以匿名路径运行。history、watch-later 和 following
这类账号级 feed 输入会在选择 media stream 前访问已认证 WEB API，应额外加入
`CredentialPreflightRequirement::authenticated_web_api_cookie()`；公开的 space dynamic 页面可以匿名访问，
不应加入这个 required-cookie preflight。restricted-area proxy fallback
会把通用 `access_key` 视为 optional：已存在的 key 会被检查并可能由 resolver 转发，缺失 key 不会阻断
自带认证或允许匿名 fallback 的 proxy URL。
显式选择的 `Input::VideoSearch` 也可能解析到 PGC；配置受限区域代理时，若通用 key 存在，embedding app 应执行相同的
proxy preflight。缺失 key 仍为 optional；无效 selection 应先拒绝，再进行 credential preflight。
intl/Bstar episode 的 media 和 subtitle path 会要求官方 intl metadata、playurl 和 subtitle 请求实际使用的通用
`access_key`。cover-only 和 danmaku-only 的
intl episode path 应跳过这个 access-key requirement，因为它们只需要 metadata 和 sidecar endpoint；
如果 profile 里存在 access key，metadata 请求仍可带上它。
intl/Bstar 和 PUGV/cheese 这类固定来源输入不应继承调用方的全局 TV/APP playurl credential
requirement，sidecar-only mode 也应跳过 media-stream preflight。
这个 report 是纯值：它会列出 requirement status、warning/blocker，以及当前所选
profile 的 `AccessKeyRenewalDecision`，但不会修改 credential storage。embedding app 如果接受短链，
应该先用 `BiliClient::parse_input(...)` 规范化输入，再判断 PGC proxy fallback 或 intl access-key
preflight 是否可能运行。嵌入项目可以把 blocker 作为 fail-fast UI，把 warning 作为非阻断 banner，或在
`should_attempt_access_key_renewal()` 为 true 时调用 `BiliClient::refresh_access_key(...)`，
并通过自己的存储层保存刷新后的 credential。该 renewal predicate 会要求先补齐缺失的非
access-key credential；但已存在且 lifecycle metadata 为 stale、expiring、expired 或 unknown
的非 access-key credential 不会阻止 refresh-ready 的通用 access key 刷新。
如果当前 requirement 选择的是 WEB cookie 或 TV `tv_access_key`，嵌入方可以从
`CredentialLifecycleCredentialStatus` 做同类策略判断：credential 已存在、状态不是 fresh、来源是
WEB/TV QR login，并且 `refresh_token_secret_present == Some(true)` 时，可先调用匹配的 WEB/TV
refresh primitive，再重试 media request。计算 lifecycle
status 和脱敏 presence 布尔值时，只含空白字符的已保存 credential 字符串会按 missing 处理。
request builder 会在使用前 trim 已保存 credential；trim 后为空的值不会写入请求。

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

## 受限区域 PGC 规划

crate 不会内置公共代理默认值。只配置你自己运营或信任的代理主机。受限区域回退只会针对
PGC playurl 区域错误尝试，而不是针对任意官方 API 失败。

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

回退成功时，条目会报告 `StreamSource::PgcProxy` 并包含解析器诊断。诊断端点会压缩到
origin，诊断消息会脱敏常见密钥模式。
上面的 API-path 示例可指向你自建的 BiliRoaming-compatible 服务：客户端请求其
`/pgc/player/web/playurl` 路由，并发送 `area`、`ep_id` 和可选的通用 `access_key`。crate 不
内置公共解析服务器，也不保证账号授权或区域可用性；服务返回的签名媒体 URL 会原样进入
plan，供下游下载器或播放器使用。

嵌入式应用若要并发尝试官方与反代的 PGC **Web playurl**，可用同一份配置创建两个 client。
`PgcWebPlayurlRoute::OfficialOnly` 只请求官方 playurl；`ProxyOnly(proxy)` 只请求指定反代
服务器（API 风格反代可能依次尝试该服务器的 Web 与 Web v2 路径）。默认的
`OfficialThenProxy` 保持现有的区域错误回退链。这些模式不改变上文独立配置的 PGC metadata 路由，也不影响
TV/APP playurl。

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

调用方负责选取胜出结果，核对 `PlaybackEntry` 的内容标识和 `source`，并通过脱敏后的
`diagnostics` 识别反代 origin 和区域。proxy-only 失败时不会悄悄切换到官方 playurl。
指定反代可使用通用 `Credentials::access_key`，但不会收到 Bilibili Web cookie。丢弃规划
future 即可取消进行中的请求；core 不会在后台继续启动解析竞速任务。

## 下载执行

下载是显式动作。库默认禁用封装。通过 `DownloadOptions::with_mux` 启用 FFmpeg 后，默认输出 MP4。
使用 `.with_mux_format(MuxFormat::Mkv)` 可输出 Matroska。
当选中的上游播放器 metadata 暴露可用章节边界时，plan 条目可能包含 `ChapterTrack`。通过
`MuxOptions::ffmpeg(...)` 启用 mux 时，这些章节会以临时 ffmetadata 交给 ffmpeg，返回的
`MuxReport::chapter_count` 会记录写入的章节数量。禁用 mux 时，章节只保留为 plan 条目上的
metadata，不会写出章节 sidecar。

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

嵌入应用需要进度 callback、但不想解析 CLI 输出时，使用 `*_with_progress` 下载方法。
`DownloadProgressEvent` 会覆盖 plan 开始/完成/失败/取消、条目开始/完成/失败、文件
开始/chunk/完成/失败、传输字节和传输诊断事件，以及 mux 开始/完成/失败。callback 是同步调用，
应保持轻量；如果 UI 更新或数据库写入可能阻塞下载任务，请把事件转发到应用自己的 channel。

已发布的 `0.9.0` 新增了 `DownloadProgressEvent::TransferBytesReceived` 和
`DownloadProgressEvent::TransferDiagnostic`。每消费一个 `bytes_stream()` 响应体 chunk，都会在
通过状态码和 header 检查后、响应体长度校验及写盘前发出字节事件；未读取就被拒绝的响应体计为 0。计数受调用方客户端透明内容
解码配置影响，因此它不是压缩实体字节数或全部网络传输流量。统计已消费的响应体字节时应累加
`bytes_delta`；
`bytes_received` 是该请求的累计值，不能再次累加。它与 `FileProgress.bytes_written` 含义不同。
整文件 HTTP 错误响应（例如 404 或 500）在消费响应体前被拒绝时，请求终态 reason 为 `InvalidResponse`，且
已接收响应体字节数为 0。
字节事件的 `request_id` 在一次文件传输操作内从 1 开始，不要仅按 ID
跨文件或独立探测调用合并请求。操作级诊断的 request ID 和 phase 可以为空。`phase` 区分自动探测、
分片预检、Range 分片、整文件请求和独立探测。
事件只带解析出的 host 和可选文件上下文，不包含请求 URL。诊断事件使用类型化信息报告候选选中/排除、
计划重试、整文件回退和请求结束，不包含上游错误文本。范围包括文件响应（媒体和旁路文件）及
CDN 探测/Range 请求，不包括 metadata、playurl 或 authentication API 请求。候选选中仅表示通过
兼容性预检，不能证明整个表示的内容相同。分片候选选中/排除会在全部候选探测结束后作为操作级诊断发出
（`request_id: None`、`phase: ShardProbe`），不会复用已发出 `RequestFinished` 的探测请求 ID。即使没有
可兼容的候选组、传输随后回退，phase 仍是分片探测。host label 只包含解析出的 host 和可选端口，不包含
URL path、query 或 credentials。探测超时使用 `TimedOut`；span/探测失败使用 `ProbeFailed`，只有显式总大小
不匹配才使用 `SizeMismatch`。字节增量仍只统计实际消费的 chunk。续传响应体的 `IncompleteBody`/
`OversizedBody` 分类优先采用 `Content-Range` 声明的 span；没有该 span 时采用文件剩余预期长度。此诊断分类
不会放宽现有的响应长度校验或续传回滚规则。
仅 scheme 不同的候选使用 `SchemeMismatch`（`scheme_mismatch`）；只有实际 path 或 query 不同时才使用
`PathQueryMismatch`（`path_query_mismatch`）。这些 reason 只描述现有的 same-scheme 兼容策略，不会改变
候选兼容规则。对于整文件请求，成功的 `RequestFinished` 会先于 `FileCompleted` 发出；只有响应体已读完并
flush、长度校验通过且必要的文件替换成功后，才会发出成功结果。HTTP 416 表示续传内容已完整时，也会走
相同的完成出口，避免重复成功事件。以失败或取消结束的文件操作不会发出 `FileCompleted`；取消或 drop 仍可能没有
请求终态诊断。
取消或 drop 的请求可能没有终态结果，但之前发出的字节增量仍有效。这些 API 包含在已发布的
`0.9.0` crate 中。

progress sink 默认启用这些事件；可重载 `wants_transfer_diagnostics()` 返回 `false` 关闭它们，
`NoopDownloadProgress` 已关闭该功能。下面的字段处理不假设操作级诊断一定包含 request ID 或 phase：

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

独立探测可调用 `probe_media_cdns_with_progress`，参数与旧 `probe_media_cdns` 相同，另加 progress
sink：

此 API 包含在已发布的 `0.9.0` crate 中。

```rust,no_run
use bbdown_core::{
    probe_media_cdns_with_progress, BiliClient, DownloadProgressSink, MediaHostOptions,
    MediaStream, Result,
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

独立探测事件的 entry/file context 均为 `None`，每次调用的 request ID 从头开始。旧
`probe_media_cdns` 仍可使用，且不会产生传输事件。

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

Archive-aware flow 也有对应的 `download_plan_with_archive_decision_with_progress` 和
`download_plan_with_archive_preflight_decision_with_progress` 方法。已有非 progress 方法仍然
可用，并会使用 no-op sink。把 `plan_completed`、`plan_failed` 和 `plan_cancelled` 视为一
次下载任务互斥的终态。显式 archive duplicate 取消和通过 `DownloadCancellationToken` 取
消的下载都会发出 `plan_cancelled`。由 token 触发的取消会返回 `Error::Cancelled`；UI 需要
区分用户停止和普通失败时，可以使用 `Error::is_cancelled()`。显式 archive duplicate 取消是
preflight decision 路径，调用方应使用 duplicate decision/report 状态，而不是把每个
`plan_cancelled` 都当成 `Error::Cancelled`。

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

UI、任务 supervisor 或 cache server 需要显式停止下载时，使用
`*_with_cancellation` 或 `*_with_progress_and_cancellation` 下载变体。同一个 token 可以从任
意 task 调用 `cancel()` 或 `cancel_with_reason(...)` 取消。执行层会在规划、开始新条目和
sidecar 前、等待 retry backoff 时、发送 HTTP request 时、流式读取 response body 时，以及
等待 `ffmpeg` mux 时检查取消。取消时，新创建的部分文件会被删除；续传文件会截断回本次
尝试前的大小；已经完成的条目保持有效，并会计入终态事件。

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

当下游任务需要稳定 UI 状态、显式取消、首选音频和字幕筛选时，可以组合使用同一组配置表面：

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

当 UI 需要展示质量选择时，先使用 `bbdown plan` 或 `BiliClient::plan_download`。
`StreamSelection::video`、`StreamSelection::audio` 和 `StreamSelection::new` 会从 plan 中
选择精确的 DASH stream id。`StreamSelection::audio_language("ja-JP")` 或
`StreamSelection::new(None, Some(30280)).with_audio_language("Japanese")` 会选择第一条
`MediaStream.language` 或 `language_doc` 与请求值大小写不敏感匹配的 DASH 音频流。显式
stream selection 会写入 archive content key，因此不同清晰度或音频语言不会互相满足 duplicate
preflight。
嵌入调用方需要单独输出某一种文件时，使用 `DownloadMode::VideoOnly`、`AudioOnly`、
`SubtitleOnly`、`DanmakuOnly` 或 `CoverOnly`。sidecar-only 模式不要求媒体 stream，且不
会启动 mux；video-only 和 audio-only 模式只选择对应 DASH stream。当后续 download
options 使用非默认 mode 时，应先用 mode-aware planning API 再调用
`DownloadPreflight::inspect`。
`DownloadPlan` 会通过 `SubtitleTrack::is_ai_generated`、`ai_type` 和 `ai_status` 保留原始
字幕 AI metadata。使用 `DownloadOptions::with_subtitle_ai_policy(...)` 可以保留全部字幕、
在同语言存在非 AI 字幕时优先非 AI 字幕、排除 AI 字幕，或只下载 AI 字幕。非默认 subtitle
AI policy 会参与 archive key，因为它会改变旁路文件集合。
弹幕旁路文件默认使用 `DanmakuFormat::Xml`；当嵌入 UI 需要 ASS-only 输出时，使用
`DanmakuFormat::Ass`；需要同时保留 XML 和 ASS 时，使用
`DownloadOptions::with_danmaku_formats([DanmakuFormat::Xml, DanmakuFormat::Ass])`。
`DownloadPathTemplates` 可定制输出根目录、条目目录和 mux 后文件名 stem，同时保持媒体和
sidecar 文件名稳定。模板字符串会渲染为一个路径组件，并在展开后清洗。输出模板可使用
`{title}` 和 `{entry_count}`；条目和 mux 模板可使用 `{title}`、`{entry_title}` 或
`{page_title}`、`{index}` 或 `{page}`、`{aid}`、`{bvid}`、`{cid}`、`{epid}` 和
`{content_id}`。数字 placeholder 支持 `{index:03}` 这样的补零格式。条目模板必须为每个选
中的条目渲染出唯一目录名；标题可能重复时请加入 `{index}` 或 `{content_id}`。如果嵌入应
用会先展示 archive preflight 结果再下载，请用后续执行时相同的 `DownloadOptions` 和模板
构建 preflight。

crate 默认会原样保留 plan 中的媒体 URL。嵌入应用如果需要 BBDown-like 的 PCDN 规避，或
需要指定自定义 UPOS host，可以在 `DownloadOptions` 上设置 `MediaHostOptions`。该策略只
应用于 DASH 和 FLV 媒体候选；封面、字幕和弹幕旁路 URL 不会被改写。

```rust,no_run
use bbdown_core::{DownloadOptions, MediaHostOptions};

let options = DownloadOptions::new("downloads").with_media_hosts(
    MediaHostOptions::bbdown_cli_default()
        .with_upos_host("upos-sz-mirrorcoso1.bilivideo.com"),
);
```

可以组合以下 builder 配置有序 CDN host pool、可选 Range 测速和并行媒体传输：

```rust,no_run
use bbdown_core::{DownloadOptions, MediaHostOptions};

let options = DownloadOptions::new("downloads")
    .with_media_hosts(
        MediaHostOptions::new().with_cdn_hosts(["edge-a.example", "edge-b.example"]),
    )
    .with_cdn_probe(true)
    .with_cdn_parallelism(4);
```

较大的 host 池可以调用 `MediaHostOptions::with_original_after_cdn_hosts(1)`，使 donor 的
常规媒体候选排在第一个指定 CDN 之后、其余 host 之前。它仍遵守已有的 host 替换策略；默认
行为会把该候选放在整个手动配置池之后。测速可能重排前 8 个候选（包括 donor），但不会一次
探测完整地区目录。

测速和并行传输只作用于 DASH/FLV 媒体，不会改动旁路文件 URL。并行度默认是 1（关闭），2 到 8
会启用并行传输；API 配置非法值会在下载计划校验或执行时明确报错。测速和分片请求要求服务端
返回有效的 HTTP Range 响应且总长度一致。计划未提供大小时，开启测速或并行传输会先用有界的
`bytes=0-0` 请求发现大小。已有非空 partial 文件仍走常规续传路径；符号链接和有多个硬链接的目标
走常规下载路径，且续传时不会因测速改变候选顺序。特殊文件目标也走常规路径。Unix 上的
no-resume 新下载可以对已有单链接普通文件分片；非 Unix 平台对已有文件保守地使用常规路径。
分片只会混用前缀样本相同、
URL scheme/path/query 相同的候选；每个分片从选定 CDN 获取一次，失败时再向其他候选重试。
并行度为 8 时最多同时发出 8 个 Range 请求。这样基准 CDN 不必再承担整份文件的验证传输，
但前缀和大小检查无法证明不同 host 的后续字节完全一致；若边缘节点提供不同版本，完成的文件可能
无声地混入不同版本的分片。测速和并行传输不保证一定提速；
改写 host 也不能证明签名 URL 一定能被另一 CDN 接受。完整分片文件成功发布后，
`DownloadProgressEvent::CdnShardCompleted` 才会报告各分片的来源 host 和字节数；被丢弃的暂存
字节不会报告为进度。事件不含签名 URL 的路径与 query；按 host 汇总即可核对最终文件的供数分布。

嵌入应用可以通过 `probe_media_cdns(client, stream, media_hosts)` 探测当前已签名的媒体表示。
它对最多 8 个候选分别读取不超过 64 KiB，返回只含 host 的标签、成功状态、耗时、吞吐量和
总大小（`CdnProbeResult`）。大小未知时，64 KiB 预算已包含用于发现总大小的 1 字节请求；
报告的吞吐量只统计后续样本请求。请只在用户明确触发时调用，因为每次探测都会对 CDN 发起真实请求。

## 下载归档和重复决策

嵌入应用应保持重复处理显式。用 `DownloadPreflight` 检查计划，把已有归档记录或输出冲突
展示给用户，然后用同一份 preflight 和用户选择的 `DuplicateDecision` 调用 executor。crate
不会提示用户。如果应用在展示和执行之间序列化 preflight，请存储完整 preflight 对象，这样
`KeepBoth` 仍会避开检查时保留的 archive-only 输出目录。executor 会在应用决策前校验
preflight 仍匹配当前归档，因此当另一个进程可能更新归档时，调用方应重新检查。
Archive 匹配会区分 single-output mode 和弹幕格式，因此 ASS-only 或 multi-format 弹幕下载
不会满足 XML-only 弹幕 preflight。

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

`DuplicateDecision::Replace` 会在已有计划输出根目录存在时先删除它，再重新下载；完成后的记
录会替换指向同一输出路径的陈旧归档记录。`DuplicateDecision::KeepBoth` 会写入下一个带后
缀的输出根目录，并保留旧归档记录，包括旧输出目录已被移除的 archive-only 记录。如果 UI
在重复预检查后选择取消，应在 preflight 后停止，不要调用下载 executor。对无冲突 preflight
传入 `DuplicateDecision::Cancel` 是安全的继续路径：如果输出冲突在执行前出现，executor
会报告它，而不是隐式替换新的输出根目录。归档记录包含内容身份、绝对输出路径、条目 id、
绝对旁路文件路径、绝对 mux 输出路径和完成时间戳；不包含媒体 URL 或凭据。条目身份使用
aid/cid 媒体 id，而不是可选 BVID 或分集 id，因此通过分集 URL 规划的 PGC 分集可以匹配之
后同一媒体的 BV/av 计划，即便其中一个计划缺少 BVID。
需要按 mode 精确查询归档时使用 `DownloadArchive::records_for_plan_with_mode`；当 UI 希
望展示同一内容在所有 download mode 下的归档记录时使用 `records_for_plan`。
`DownloadPreflight::inspect` 也会把相同计划输出路径的归档记录视为重复，即便内容身份不同
且旧输出目录已经不在磁盘上。把归档存放在所选输出根目录和任何归档保存旁路路径之外的
JSON 文件路径；`DownloadArchive::save` 会拒绝目录目标。如果归档路径是符号链接，
`DownloadArchive::save` 会更新符号链接目标，而不是替换链接本身。

仅追加式弹幕刷新是针对已下载条目的独立归档操作。用相同输入和 selection 按
`DownloadMode::DanmakuOnly` 生成 plan，加载归档，然后调用
`BiliClient::update_danmaku_for_archive`。仅弹幕模式的规划不依赖媒体 playurl 是否可用。
该方法按 aid/cid 匹配归档条目，下载当前 XML 弹幕数据，将新弹幕追加合并到
`danmaku.xml`，重新生成所选派生格式（例如 ASS），更新归档条目的旁路文件列表，并返回带类型的
`DanmakuUpdateReport`，其中包含每个条目已有、拉取和追加的弹幕数量。XML 始终作为更新的基准文件；
`DanmakuUpdateOptions::with_danmaku_formats([DanmakuFormat::Ass])` 会根据合并后的 XML 新增或刷新
`danmaku.ass`。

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

如果调用方自行管理旁路文件存储，可以直接使用 `merge_xml_append_only(existing, fetched)`，
无需访问 `DownloadArchive`，即可复用相同的 XML 级仅追加合并逻辑。

当嵌入应用需要保留 XML 历史，并将归档与旁路文件一起发布时，使用
`DanmakuUpdatePolicy::Preserve` 和 `stage_preserving_danmaku_update_for_archive_file`。暂存
结果提供不可变报告、更新后的归档快照、暂存文件列表，以及各文件的 ASS 生成事件统计。
ASS 会从合并后的 XML 重新生成，不会保留旧 ASS 文档。
每个暂存文件都提供目标路径、目标原先存在时的预期字节，以及完整的新输出字节。调用方可以先检查这些值，
再消费暂存结果并调用 `publish()`：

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

暂存结果会记录预期内容，发布前会重新校验选定的目标。`StagedDanmakuFile::path()` 返回解析
父目录符号链接后的选定目标；发布时会针对该目标重新校验逻辑路径别名。发布准备阶段会捕获已有目标的
Unix 权限位或可移植的只读设置，将其应用到替换文件和恢复副本，并在替换目标前再次校验。
Windows 删除待替换目标时会临时清除其只读属性；删除失败会恢复原属性，回滚时也会将捕获的属性
重新应用到恢复文件。新建输出沿用默认创建权限。调用方需要协调 File Provider 将占位文件物化为
实际文件的过程，以及其他并发写入；校验可以检测变化，但不会锁住外部写入方。检测到发布错误时会尝试
回滚；如果回滚无法完成，错误会指出保留的恢复文件。调用成功不代表旁路文件和归档之间具备崩溃或
断电原子性。`Preserve` 会保留 XML 历史，只追加与历史不匹配的新弹幕。优先使用 `p[7]` 中的正
ASCII 十进制 ID，并统一忽略前导零：ID 相同，即使拉取后的元数据或文本改变也视为匹配；ID 不同，
即使文本相同也会追加。ID 缺失、为零或格式无效时，改用完整 `p` 属性和解码后的文本作为匹配依据。
只有无命名空间或与 `<i>` 根元素同命名空间的 `<d>` 元素参与匹配和 ASS 渲染；已有 XML 中其他
命名空间的元素会作为未知内容保留。追加节点会携带来自拉取文档的必要命名空间声明，因此根元素命名空间
相同但前缀不同或使用默认命名空间时，绑定仍会保留；根元素命名空间不同时，追加会失败。每次都会从
完整合并 XML 重建所选 ASS，旧自定义样式和事件会被丢弃。没有 XML 基线时，旧 ASS 事件不会作为历史，
生成的 ASS 只反映本次拉取的 XML 数据。`ass_statistics()` 会为每个 ASS 输出报告
`generated_events`。

## 端点覆盖

测试、本地 mock 或受控 gateway 部署可使用 endpoint builder。

```rust,no_run
use bbdown_core::{ClientConfig, EndpointConfig};

let endpoints = EndpointConfig::default()
    .with_api_base("http://127.0.0.1:8080")
    .with_pgc_base("http://127.0.0.1:8080")
    .with_comment_base("http://127.0.0.1:8081");

let config = ClientConfig::default().with_endpoints(endpoints);
```

## 兼容性建议

- 使用 `Default`、`new` 和 `with_*` 方法构造配置值，而不是结构体字面量。
- 通过字段访问或 serde 序列化读取输出模型；除非测试确实需要本地 fixture，否则避免在下
  游代码中构造输出结构体。
- 不要把凭据、二维码登录扫码 URL、QR payload 和 credential-health 原始请求细节写入日志
  或 crash report。
- 把受限区域代理主机视为可信基础设施，因为媒体 URL 和 access key 可能经过这些主机。
