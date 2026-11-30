[ [English](user-guide.md) | 简体中文 ]

# 用户指南

## 范围

BBDown Rust 当前提供可复用的 `bbdown-core` package / `bbdown_core` crate 和一个 CLI，用
于确定性的元数据解析、下载计划解析、媒体下载执行、旁路文件下载、append-only 弹幕旁路文
件更新，以及可选 `ffmpeg` 封装。支持的输入家族包括普通视频、PGC 和 intl 分集、PUGV/cheese
课程、B23 短链接、收藏夹、空间投稿、合集、系列、首页推荐、单视频相关推荐、观看历史、
稍后再看列表、关注 feed 和空间动态 feed。

## 发布归档

GitHub release 提供预打包的 `bbdown` CLI 归档，覆盖 Linux x86_64、macOS x86_64、
macOS aarch64 和 Windows x86_64。下载与你的平台对应的归档，按需使用旁边的 `.sha256`
文件校验，解压后把 `bbdown` 或 `bbdown.exe` 二进制放到 `PATH` 中。归档也包含英文和简体
中文 README、用户指南、嵌入指南、架构指南，以及 `LICENSE`。安装二进制后，可运行
`bbdown --version` 确认归档版本。

## Crate 发布

crates.io 发布目标是可复用的 `bbdown-core` library package。使用 `just publish-dry-run`
可以在本地执行锁定版本的 dry run，并允许工作树存在未提交修改；使用
`just publish-dry-run-strict` 或 `cargo publish --dry-run -p bbdown-core --locked` 可以复现
干净 CI 门禁。`bbdown-cli` 包标记为 `publish = false`；CLI 应通过 GitHub release 归档安
装或分发。`0.9.0` 增加类型化 CDN 传输诊断，以及通过 WBI 签名的个人空间动态 feed 请求（包括分页请求）。
`0.10.0` 引入单视频相关推荐、适用于关注与空间动态 feed 的有界元数据分页 API，以及设备 Cookie 缺少值时的认证
SpaceDynamic 初始化。它还记录可复现的 CDN 性能 baseline；两次新增样本中，各自的顺序下载都快于对应的 Range
对照组。`0.10.0` 未实现自动 CDN 路由或自适应策略。相关推荐 CLI 输入需要 `0.10.0` CLI，新的库 API 需要
`bbdown-core = "0.10"`；`0.9.0` 不包含这些功能。如果 `0.10.0` 二进制或 crate package 尚不可用，请使用对应的源码检出
或本地 path dependency。`0.11.0` 源码版本增加普通视频搜索及选中条目的 PGC 识别、国内 PGC 分集分组、时间表与电影/电视剧索引 metadata、热门视频 metadata 和全站排行榜 metadata。排行榜不再有任意设置的 100 条上限，每个响应默认限制为 1 MiB。这些功能不增加频道、话题、自动 CDN 路由、持久化 CDN 健康状态或自适应 CDN 策略。请参阅 [v0.11.0 发布说明](release-notes/v0.11.0.zh-CN.md)，并查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解归档可用性。`0.8.0` 增加了保留历史的弹幕刷新和账号身份 API，并延续
`0.7.0` 的网络与下载器功能。已发布的网络功能包括可选 CDN 选择、探测和并行传输、内置网络目录，以及独立的 PGC Web playurl 路由。
这些控制都需要显式选择；目录是快照，
只有用户运行探测或选定路由时才会检查列出的端点。嵌入调用方仍应优先使用
`DownloadOptions::new`、`StreamSelection::new`、`Default` 等构造器，而不是 public struct 字面量，并把公开的 plan
输出容器视为会随 crate 成熟继续新增字段的被消费数据表面。

## Library 嵌入

当另一个 Rust 项目需要 typed metadata、下载计划、下载执行报告或受限区域解析器诊断，而
不希望启动 CLI 时，可以使用 `bbdown-core` package 中的 `bbdown_core` crate。仓库的
[嵌入指南](embedding.zh-CN.md)提供了 `ClientConfig`、`EndpointConfig`、credentials、受限
区域代理和 `DownloadOptions` 的可复制示例。

嵌入调用方应保持配置构造基于 `Default`、`new` 和 `with_*` 方法。此工作区中的 CLI 使用
同一路径，因此这些 builder 会被常规 CI 和 mock e2e 测试覆盖。

## 元数据

使用 `info` 解析元数据：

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

Season、media 和 `cheese/ss...` 输入在非交互模式下需要 `--select`。支持的 selector 是
`latest`、`all`、`episode:<epid>`、数字 index selector 和 `page:<index>`。`current` 只对
`ep`、`cheese/ep` 和 `bilibili.tv` 分集 URL 有意义，因为这些输入本身已经标识当前分集。

数字 index selector 适用于普通视频分 P、PGC/PUGV 分集序号，以及批量集合条目序号。可以
使用 `--select 2`、`--select page:2`、`--select 1,3-5` 或
`--select page:2-4,7`。列表和范围会保留请求顺序，并对重复 index 去重。
`episode:<epid>` 仍然表示精确 PGC episode id，而不是分集序号。

国内 PGC season metadata 还会在 `info` 输出中提供 `episode_groups`。每组包含 `kind`（`main` 或
`section`）、可选的上游 `source_id` 和 `title`，以及 `episode_positions`。这些位置是完整
`SeasonMetadata.episodes` 列表中的零基位置；它们既不是 episode id，也不是面向用户的一基分集序号。
分组顺序、section 标题、空 section 和重复标题都会保留上游 season 响应中的形式。main 组的标题和 id
取自上游提供的 `positive` 对象，缺少的值保持 `null`。即使 `--select` 只选择部分分集，
`info --json` 仍包含完整分组；
人类可读的 `info` 会显示组标题以及每个成员的全局分集序号和标题。`latest` 仍选择最后一集正片；
下载规划使用所选分集，也包含明确选中的补充内容。现有平铺选择器的含义不变，Intl 和 PUGV season
仍保持平铺行为。
在完整的解析 JSON 中，分组位于 `season.season.episode_groups`，所选分集位于
`season.selected_episodes`。

PGC season 和 review metadata 请求会使用配置的 PGC base，并访问 `/pgc/view/web/season` 和
`/pgc/review/user`。CLI 可通过 `--pgc-base http://127.0.0.1:8080`（或 `BBDOWN_PGC_BASE`）选择
可信的本地或私有 metadata gateway。服务必须实现这些精确路由及请求所需的兼容响应 payload。
现有 `PgcWebPlayurlRoute` 只控制 Web playurl 请求，不会路由 metadata。本功能不提供公共 gateway
或 metadata 自动回退。

收藏夹、空间投稿、合集、系列、首页推荐、观看历史、稍后再看列表、关注 feed 和空间动态 feed 都是批量输
入。使用 `--select latest` 可选择上游列表顺序中的第一个解析条目。JSON metadata 会在
`collection.collection.items` 保留完整解析到的集合条目列表，并在 `collection.selected_items`
报告当前选中子集；空集合是有效的空列表。

收藏夹 URL 可来自 shorthand id、空间 favlist 页面、canonical `/list/ml...` 页面，以及
`/medialist/.../ml...` 页面。空间合集和系列 URL 会保留
`/space.bilibili.com/<mid>/...` 或 `/list/<mid>?sid=...` 中的 owner mid，让解析器可以使用
新的 owner-scoped 空间 API。
推荐输入支持 `recommendations`、`recommendation`、`recommend` 和 B 站首页 URL。它会拉取
首页推荐批次，目前只输出普通视频 `av` 卡片；非视频推荐卡片会被跳过，显式 index
selection 需要时会在安全上限内继续请求后续 `fresh_idx` 刷新批次来覆盖过滤后的普通视频卡
片。
单视频相关推荐支持 `related:<video>`，其中 `<video>` 可以是数字 aid、`av`/`BV` 标识或 B
站官方桌面站/移动站视频 URL（包括 `https://m.bilibili.com/video/...`）。它从
`/x/web-interface/archive/related` 读取一批有限结果；不会翻页、不
会递归请求相关推荐，也不会读取源视频 metadata。结果保留上游顺序，排除源视频、无效条目和
OGV 条目，并按 aid 去重。`--select` 按结果列表序号选择；不带 selector 或使用
`--select all` 时，`info` 返回整批结果，`plan`/`download` 处理所有选中条目。`latest` 表示
上游返回的第一条相关推荐。首页 aliases 和首页 URL 仍然表示首页推荐 feed。该端点沿用普通
WEB API 请求路径，也可能接受已配置的 cookie；上游可能限制匿名请求。
单视频相关推荐于 `0.10.0` 引入；`0.9.0` 不包含此输入。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。
观看历史输入支持 `history` 和 `https://www.bilibili.com/account/history`。它需要已认证的
WEB cookie，目前只输出普通视频 `archive` 记录；PGC、直播或专栏等其它历史记录 business
类型会被跳过，直到这些条目形态有专门的 collection planning 支持。
稍后再看输入支持 `watchlater`、`watch-later`、`watch_later`、`later`、`toview`、
`https://www.bilibili.com/watchlater` 和 `https://www.bilibili.com/list/watchlater`。它需要
已认证的 WEB cookie，并输出该账号稍后再看列表中的普通视频。
关注 feed 输入支持 `following`、`https://t.bilibili.com/` 和
`https://www.bilibili.com/account/dynamic`。它需要已认证的 WEB cookie，目前输出该账号关
注 feed 中的普通视频 archive 卡片。空间动态 feed 输入支持
`https://space.bilibili.com/<mid>/dynamic`，可以匿名访问，目前输出公开普通视频 archive 卡
片；非视频动态卡片会被跳过。请求（包括分页续页）使用 WBI 签名。
从 `0.10.0` 起，认证 SpaceDynamic 请求若要获取新 feed、且配置 Cookie 对 `buvid3` 或
`buvid4` 没有非空值，会获取服务器签发的设备 Cookie 值。值只用于临时请求 header，并缓存在克隆共享的客户端内存中；
不会修改已配置凭据。Following feed 不使用此初始化流程。

## 普通视频搜索

普通视频搜索包含在 `v0.11.0` 源码版本中。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。

使用 `search` 获取一页有界的普通视频关键词搜索 metadata：

```bash
bbdown search "Rust async" --json
bbdown search "Rust async" --page 2 --order pubdate --json
```

关键词去除首尾空白后须为 1 至 200 个 UTF-8 字节，且不能包含控制字符；不符合要求时会报错，不会静默截短。
WBI 签名和发送请求前，搜索规范化会移除 ASCII `!`、`'`、`(`、`)` 和 `*`，并再次去除首尾空白；
规范化后若关键词为空，则会报错拒绝请求。

`--page` 默认为 `1`，可使用任意正整数页码。`--order` 默认为 `totalrank`，支持
`totalrank`（综合排序）、`click`（播放量）、`pubdate`（发布时间）、`dm`（弹幕量）、`stow`（收藏量）和
`scores`（评论量）。每次按上游完整页面读取，最多 20 条原始记录；
没有会跳过上游结果的本地 page-size 参数。输出包括服务端返回的正页码（若响应缺少该字段，则使用请求页码）、
页大小、上游报告的总条数和总页数；如果 API 提供续页，会包含基于实际页码计算的 `next_page`。
需要下一页时显式传入另一个 `--page`。

如需通过现有普通视频路径解析搜索结果，可使用 `search:<keyword>` 或带有 `keyword`、`page` 和
`order` 查询参数的 Bilibili 官方视频搜索 URL：

```bash
bbdown info 'search:Rust async' --select 1,3-4 --json
bbdown plan 'search:Rust async' --select 2 --json
bbdown playback 'search:Rust async' --select 2 --json
bbdown download 'search:Rust async' --select 2 --output-dir downloads
```

这些通用命令必须显式传入数字选择、范围或 `all`。序号是该命令本次查询页面内的一基序号；`all` 表示该
有界页面中的全部结果。每次使用 `search:<keyword>` 或搜索 URL 都会重新查询，上游顺序可能变化，
因此 `--select N` 不会锁定之前展示页面里的条目。要精确处理刚展示的搜索结果，请将页面条目的 BVID 或 aid
作为普通视频输入。只有选中的条目会交给普通视频解析器补充 metadata、规划、播放或下载。独立的
`search` 命令不会补充视频详情、解析流或下载媒体，也不会加载凭据文件或要求指定的 credential profile 存在。
选中的普通 UGC 结果按集合条目行为只使用第一个视频分 P（P1）。
如需选择其他分 P，可取出已选结果的 BVID 或 aid，再将其作为普通视频输入并使用原有的 `--select` 页码。

直接使用已展示条目的 BVID 或 aid 会保留现有直接视频行为。PGC 自动识别只在通过搜索输入选择条目时运行。
此路径确认 PGC 分集后，如需后续命令固定到同一分集，请使用 plan 中返回的 `epid`，并传入 `ep<ID>`；
直接 BV/aid 输入不会继承搜索选择中的 PGC 上下文。

搜索列表仍是普通视频搜索，保留现有 collection JSON 形状；搜索条目本身不会新增 PGC 分集字段。若选中 BVID 或 aid
的官方 `view` 响应在 `data.redirect_url` 中返回 `bilibili.com` 或 `www.bilibili.com` 下匹配
`/bangumi/play/ep<ID>` 的分集链接，解析器会通过 `--pgc-base` / `BBDOWN_PGC_BASE` 请求
`/pgc/view/web/season?ep_id=<ID>`。只有返回的 season 包含该分集且 aid 与选中视频一致时才接受识别。
规划、播放和下载会保留已确认的 epid 和 cid。无法确认的分集重定向会明确报错，不猜测 PGC 身份，
也不会把普通错误当作区域限制。PGC Web 使用配置的 Web playurl 路由；Web 和 APP 沿用现有受限区域代理回退。
TV playurl 语义不变。

搜索 metadata 使用 `--api-base` / `BBDOWN_API_BASE` 请求 `/x/web-interface/nav` 和
`/x/web-interface/wbi/search/type`。调用方可指定可信且兼容的服务，但该服务必须实现这两个端点及其响应格式；
`--pgc-base` 用于 PGC metadata，`PgcWebPlayurlRoute` 只控制 PGC Web playurl。这两个搜索请求以匿名方式发送，
不会收到已配置的 credentials 或 Cookie。显式选择结果后，metadata hydration 会回到普通视频解析器，
并遵循它现有的 credential profile 规则。搜索每页最多发起两次 API 请求，每个 JSON 响应上限为
1 MiB，并使用已配置的请求超时。兼容服务或请求成功都不保证特定区域可用。
本功能记录的匿名实时探测只确认搜索 metadata 可用；它不能证明实际 `view` 或 playurl 可访问，也不能证明播放规划或下载可用。

## 热门视频 metadata

`popular` 命令包含在 `v0.11.0` 源码版本中。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。

获取一页热门视频 metadata：

```bash
bbdown popular --json
bbdown popular --page 2 --page-size 10 --json
```

页码默认是 1，每页条数默认是 20，范围为 1–20。每次调用通过 `--api-base` / `BBDOWN_API_BASE`
向 `/x/web-interface/popular?pn=<page>&ps=<page-size>` 发起一次匿名 GET。响应上限为 1 MiB，使用配置的请求超时。
请求不跟随重定向。此命令只使用 `api_base` 和请求超时；不会读取凭据 profile，也不会执行凭据预检、续期、resolver、
受限区域或 PGC 配置逻辑。它不会读取或发送已配置的凭据、Cookie 或 access key。配置的兼容端点需要支持此路由及其响应格式。

JSON 返回 `requested_page`、`requested_page_size`、`has_next`、`next_page` 和 `items`。上游响应只提供
`data.list` 和 `data.no_more`，不回显页码或总数，因此结果中的页码字段表示请求参数；是否有下一页由
`no_more` 决定。热门列表可能在请求之间变化，因此本 API 不承诺固定快照、稳定顺序或总数，也不会自动翻页。

条目包含正数 `aid`、可选 `bvid`、`title`、可选作者、时长，以及可选展示 metadata 和计数。如果存在 BVID，其解码后的
aid 必须与该条目的 aid 相符；冲突时会拒绝整个响应。缺少 BVID 时保持缺失，不会合成。这是纯 metadata：
命令不会补充视频详情、解析 playurl，也不会请求图片或媒体内容。它不会增加通用 input，也不会对选中行做
PGC 自动识别。如需指定展示条目，请显式把其 BVID 或 aid 传给现有命令；后续沿用普通直接视频行为和既有访问规则。
全站排行榜由单独的 `bbdown ranking` 命令提供。

## 全站排行榜 metadata

`ranking` 命令包含在 `v0.11.0` 源码版本中。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。

获取当前全站排行榜：

```bash
bbdown ranking
bbdown ranking --json
bbdown ranking --max-response-bytes 2097152 --json
```

每次调用使用 `--api-base` / `BBDOWN_API_BASE`，并且最多先向 `/x/web-interface/nav` 发起一次匿名 GET，以获取公开的
`wbi_img` 密钥。`code` 为 `0` 或 `-101` 时会接受该响应并提取密钥。随后发起一次 WBI 签名 GET，请求路径为
`/x/web-interface/ranking/v2?rid=0&type=all&web_location=333.934`；签名器会添加 `wts` 和 `w_rid`。排行榜分区和类型固定。
每个请求使用配置的请求超时且不跟随重定向；每个响应默认上限为 1 MiB。`--max-response-bytes` 设置一个正数字节上限，并将同一上限分别应用于每个响应；每个响应都可使用完整上限，不共用合计字节预算。
该值必须大于 0；传入 0 会在发起任何 HTTP 请求前被拒绝。不会引入导航密钥缓存。所有有效排行榜条目均按上游顺序返回，不设任意条目数上限。

调用只使用 `api_base`、请求超时和响应大小选项。命令不会读取凭据 profile、执行凭据预检或续期、初始化设备 Cookie，也不会使用账号凭据、Cookie、ticket 端点、resolver、受限区域或 PGC 路径。配置的服务必须支持导航和排行榜两个路由、查询参数及响应格式，并能转发签名后的排行榜查询。
API 错误会沿用命令的正常错误返回路径；端点兼容不代表请求一定成功。

JSON 结果包含可选的 `note` 和 `items`。每个条目包含一基的 `rank`（按响应中的位置生成）、`aid`、可选 `bvid` 和
`title`。缺失、null、空字符串或仅含空白的 BVID 会保持缺失。可选字段包括 `author`、`author_mid`、`duration_seconds`、`pub_time`、`cover_url`、`description`、
`category_name` 和 `stats`。`stats` 包含可选的播放、弹幕、评论、收藏、投币、分享和点赞计数。列表没有固定时间周期且会动态变化，
不同请求不共享固定快照，API 不承诺总数或稳定顺序。本切片不提供分页，也不支持配置分类或类型。

此命令只返回 metadata，不会补充详情、解析 playurl 或请求图片、媒体。它不会增加通用 input，也不会对选中行做
PGC 自动识别。如需指定某个条目，请显式把其 BVID 或 aid 传给现有命令；后续沿用普通直接视频行为和既有访问规则。

## 分区视频批次

`v0.11.1` 源码版本增加了仅提供 metadata 的命令：

```bash
bbdown category list --rid 1 --json
bbdown category list --rid 13 --batch-size 15 --max-response-bytes 2097152 --json
```

该命令通过已配置的 API base 向 `/x/web-interface/newlist?rid=<rid>&pn=1&ps=<batch-size>` 发起一次匿名请求。默认批量大小为 20，默认解码响应上限为 1 MiB；可用 `--max-response-bytes` 调高或调低字节上限，且没有任意的条目数量上限。三个查询值（`rid`、批量大小和字节上限）都必须为正数；不额外限制其数值上限。命令只使用请求超时和 API base，不跟随重定向，也不初始化凭据或 PGC resolver。配置的 API base 必须支持此路径、查询参数和响应 envelope。

有效 archive 批次中的所有条目会在响应上限内按源顺序保留；必需字段格式错误时整批失败，不会静默丢弃条目。请求批量大小不保证 service 返回相同数量的条目。已测试的 endpoint 可能在 `archives` 非空时仍返回 `page.count=0`；测试中的 `pn=2` 也未推进样例条目，因此此 API 固定使用 `pn=1`，不提供总数或续页字段。它不保证排序稳定或条目最新。`category_id`/`category_name` 对应条目的 `tid`/`tname`，`category_v2_id`/`category_v2_name` 对应 `tidv2`/`tnamev2`；两组字段分别描述返回条目，不推断它们与请求 RID 或彼此之间的关系。该命令不增加通用输入、条目选择、详情 hydration、playurl 解析或下载。可选实时配置命令见下文；完整或当前生效的分类体系、分页、动态频道 feed 和话题页仍属于后续工作。

## 分区导航菜单快照

`v0.11.1` 源码版本提供离线目录命令：

```bash
bbdown category catalog --json
```

该命令读取内置 JSON，不使用客户端、网络、凭据、resolver 或请求超时。Rust 独立函数 `bbdown_core::category_catalog() -> bbdown_core::Result<CategoryCatalog>` 提供相同的离线数据。每个目录条目包含 `name`、`url`、可选的 `channel_id`、`sub_channel_id`、`tid` 和递归 `children`。这些导航 ID 相互独立：`channel_id` 和 `sub_channel_id` 不会转换成 `tid`。

数据是前端内置的 `channelList` 回退菜单快照，不是实时或完整的分区分类体系。前端可能在运行时从远程 key-value 菜单替换它；该命令不会获取远程覆盖项，也不包含单独的 `sideChannelList`。快照按源顺序包含 28 个根条目和 114 个嵌套条目，其中 12 个没有 `tid`，`tid` 17 和 138 在菜单中重复，`tid=246` 出现在两个不同的汽车子项中，并混合 UGC、PGC 和非视频目的地。它没有 UGC/PGC 类型标记，因此不能据此断定所有 `tid` 都可用于 `category list`，也不能断定所有路由都列出视频。可显式将已知选中的 `tid`（例如此快照中动画项的 `1`）传给 `bbdown category list --rid 1`；不会自动转换 ID 或列出内容。

快照提供 `scope=bundled_channel_menu_fallback`、`captured_at=2026-10-22T22:32:44.646206Z`、`source_url=https://www.bilibili.com/c/douga/`、`source_asset_url=https://s1.hdslb.com/bfs/static/shanks/channel/assets/index-bedd2c00.js` 和 `source_asset_sha256=e9a6380a51acb054d8728db716a10a13818371a7834ba5f4f53a4b7872cfcbcb`。`captured_at` 表示抓取 asset 的时间，不是上游修订版本。URL 会规范为 HTTPS，并移除仅用于追踪的 `visit_id` 参数；菜单路径、功能性查询参数和功能性 URL fragment（例如 VLOG 的 `#/530003`）会保留。CLI 人类可读输出将子条目置于父项下，并把导航 ID 与 `tid` 分开；JSON 包含来源信息和全部条目字段。

这是导航快照，不是 ID 转换、通用 URL 解析、内容枚举或视频列表。仅在明确选择 RID 后使用 `category list`。下文的可选实时命令读取远程配置；完整的当前生效或可见菜单、完整分类体系、自动路由分类、动态频道 feed 和话题页仍属于后续工作。

## 实时频道菜单配置

`bbdown category catalog --live [--max-response-bytes N] [--json]` 是当前源码检出中的可选网络请求。不带 `--live` 时，`bbdown category catalog [--json]` 仍返回上文所述的内置离线回退快照，不发起请求。

实时模式使用已配置的 API base 和正数请求超时，向 `/x/kv-frontend/namespace/data?appKey=333.1339&nscode=10` 发起一次匿名 GET，且不跟随重定向。请求发送已配置的匿名 `User-Agent`、`Accept: application/json` 和固定的 `Referer: https://www.bilibili.com/`，不会发送 Cookie 或 access key。实时模式不加载凭据、PGC metadata、resolver 或受限区域代理配置。

`--max-response-bytes` 的默认正数上限为 1 MiB，同时限制解码后的 HTTP 响应字节数，以及所选记录编码字节与每个生成的根节点 key 的 UTF-8 字节数之累计值；重复 key 的每次引用都会在展开前重复计入字节总量。不设任意条目数量上限，也不承诺字面意义上的堆内存字节上限；较大的配置可调高同一个上限。缺失或格式错误的必需来源字段（包括排序数组及其引用记录）会明确报错，不会静默回退到离线快照。

结果包含 `scope=remote_channel_menu_config`、可选且不解释的 `version_id` 和 `app_version_id`，以及有序的 `entries`。每个递归条目包含可选根 `key`、`name`、`url`、`route`、可选 `channel_id`、`sub_channel_id`、`tid`、`season_type`、`enable_sub` 和 `children`。根 KV key 不等同于 route 或分类 ID；子项没有根 key。明确为零的 TID 和重复条目都会保留。空 URL 保持为空，协议相对 URL 会规范为 HTTPS。数值型 `enable_sub` 按原样保留；即使值为零，也会返回所有配置的子项。不推断 UGC/PGC 类型或 RID 映射。

这是远程配置 metadata，不能证明网站实际生效或可见的菜单：运行时选择、未排序条目、侧边菜单组，以及未列入来源排序的条目不属于此 API。它不会枚举内容、创建 feed 或页面、hydration 条目、请求 playurl 或媒体，也不会把菜单 ID 自动转换成 `category list --rid`。空配置数组会成功返回零个条目的菜单。wire 字段和 API 用法见嵌入指南。

## PGC 时间表

时间表命令包含在 `v0.11.0` 源码版本中。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。

获取番剧（默认类型）或国创的上游时间表：

```bash
bbdown timetable --json
bbdown timetable --type anime --json
bbdown timetable --type guochuang --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type anime --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities timetable timetable --type guochuang --json
```

默认情况下，命令通过配置的 PGC metadata base（`--pgc-base` / `BBDOWN_PGC_BASE`）向
`/pgc/web/timeline/v2` 发起一次匿名请求；番剧只传 `season_type=1`，国创只传
`season_type=4`。如需使用调用方选择的服务，请像上方示例一样，在命令前提供全局 service base 和
capabilities，并单独声明 `timetable` capability。服务必须支持此 endpoint 及其响应格式；仅声明
`season` 或 `media-review` 不会启用时间表路由。Service-only 路由不会回退到 `--pgc-base`、官方 API
或代理。请求不会发送已配置的 credentials 或 Cookie，也不会跟随重定向。解码后的响应上限取 service
限制（默认 8 MiB，或所配置的 service 上限）与时间表 1 MiB 上限中的较小值。此能力与只负责 PGC Web
playurl 的 `PgcWebPlayurlRoute` 分开。

JSON 包含所选 `kind`、上游单独返回的 `latest` 区块，以及按上游顺序排列的 `days`。每一天会保留来源的
`date`、`date_ts`、`day_of_week`、`is_today` 和分集列表，包括空日期。每个分集包含可选正数
`episode_id`、`season_id`、标题、`pub_index`、`pub_time`、`pub_ts`、`published` 状态、`delayed`
状态、可选 `delay_index`、可选 `delay_reason` 和可选 `cover_url`。
`latest` 原样作为服务端单独区块保留；字段名本身不代表额外的新旧判断或选择语义。`date` 与
`pub_time` 是服务端提供的标签；客户端不会将其转换为本地时区。响应是服务端定义的单个窗口；命令不提供日期范围、分页或本地窗口参数。

如果某行带有 `episode_id`，可将对应的精确 `ep<ID>` 传给现有 `info`、`plan`、`playback` 或
`download` 命令。没有分集 ID 时不会合成 ID；该行仍保留 `ss<ID>` season ID，后续须通过现有
season 流程显式选择分集。时间表只提供 metadata。`published: false` 不保证分集可播放或可下载；
已发布分集仍受现有账号与区域访问条件限制。电影与电视剧分类索引 metadata 可通过下文单独的 `pgc-index` 命令读取。

## PGC 电影与电视剧索引

`pgc-index` 命令包含在 `v0.11.0` 源码版本中。请查看[官方 Releases](https://github.com/Joey-Project/BBDown-rust/releases)了解 CLI 归档可用性。

按页读取电影（默认类型）或电视剧列表，也可读取该类别的筛选条件：

```bash
bbdown pgc-index list --type movie --page 1 --page-size 20 --order play --json
bbdown pgc-index list --type tv --order follow --ascending --area '<keyword from filters output>' --json
bbdown pgc-index filters --type movie --json
```

源码检出可通过调用方选择的 metadata service 路由两个索引 endpoint，并单独声明 `index` capability。
全局 service 参数放在命令前：

```bash
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index filters --type movie --json
bbdown --pgc-metadata-service-base https://metadata-gateway.example \
  --pgc-metadata-service-capabilities index pgc-index list --type tv --page 1 --page-size 2 --order play --json
```

未提供这组参数时，现有配置的 `--pgc-base` 路由保持不变。Service-only 路由对电影和电视剧类别的
`/pgc/season/index/result` 与 `/pgc/season/index/condition` 都要求 `index` capability；请求为匿名请求，不跟随重定向，
也不会回退到配置的 PGC base 或代理。它保留现有查询参数及筛选/排序解析值。解码后的响应上限取索引现有 1 MiB
上限与 service 上限中的较小值（service 默认为 8 MiB，也可配置）。

list 命令只返回一页 metadata。默认类型为电影、页码为 1、每页 20 条，按播放量降序；每页大小为 1–20。
电影支持 `play`、`updated`、`release-date` 和 `score` 排序；电视剧支持 `play`、`updated`、`danmaku`、
`follow` 和 `score`。`score` 只支持降序。其它支持的排序可用 `--ascending` 选择升序。筛选参数使用对应
`filters` 命令返回的原样 `keyword` 值（`--style` 对应上游 `style_id` 字段）；不同类别的名称、ID 和上映日期区间可能不同，
客户端会按原值传递，不会推断跨类别映射。

每条命令通过 `--pgc-base` / `BBDOWN_PGC_BASE` 向对应的 PGC metadata 端点发起一次匿名请求。列表调用不会自动读取筛选条件、
自动翻页、加载 season metadata 或解析流。配置的兼容服务需要支持相应端点；`PgcWebPlayurlRoute` 只选择 PGC Web playurl 路由。
请求不会加载凭据 profile，也不会发送已配置 credentials 或 Cookie；请求不会跟随重定向，使用配置的 request timeout，单个 JSON
响应上限为 1 MiB。筛选值必须非空、不含控制字符，且不超过 256 个 UTF-8 字节。filters 响应最多包含 32 个筛选组、合计 4096 个筛选值和 64 个排序选项。列表输出包含服务端实际页码和每页大小、总数，并在有后续页面时提供 `next_page` 提示。

列表项包含正数 `season_id`、可选 `media_id` 和 `first_episode_id`、标题，以及可选副标题、封面、`index_show`、完结状态、评分、排序文案
和 season 状态。episode ID 指上游的第一集，不一定是最新一集。缺失的 ID 会保持为空；列表条目不保证 season 或分集实际可访问。
可将 `ss<ID>` 或 `md<ID>` 显式传给现有 season 流程并选择分集；`latest` 仍表示现有语义中的最后一集正片。已存在的精确分集 ID
可以在既有访问条件下作为 `ep<ID>` 使用。此 metadata 命令不会增加通用 input、自动分页 hydration 或下载行为。其它 PGC 类别与热门/排行榜列表属于独立工作。

## 下载计划

使用 `plan` 解析流、字幕和弹幕可用性：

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

JSON 输出包含：

- `entries`：选中的页面、分集或批量集合条目。
- `streams.qualities`：当前可选择的 DASH 视频质量 id，并可附带 playurl 响应中的说明。
- `streams.accept_quality`：为兼容保留的原始 accepted video quality id。
- `streams.videos`：DASH 视频轨道。
- `streams.audios`：DASH 音频轨道，包括可用的 Dolby 或 FLAC 音频，以及上游提供的
  `language` / `language_doc` metadata。
- `streams.flv_segments`：playurl 响应使用 `durl` 时的 legacy FLV 分段。
- `cover_url`：可选封面图片 URL，供下载封面旁路文件使用。
- `subtitles`：发现的字幕轨道；当上游返回 AI 生成字幕信息时，会包含
  `is_ai_generated`、`ai_type` 和 `ai_status` metadata。
- `chapters`：从选中播放器 metadata endpoint 发现的可选章节 metadata。
- `danmaku.xml_url`：条目 `cid` 对应的 XML 弹幕端点。

规划没有副作用。它不会创建文件、下载媒体或调用 ffmpeg。对于批量输入，规划只抓取并输
出选中的条目，因为 collection metadata 属于 `info` 输出。面向人类的 plan 输出会列出相同
的可选质量 id 和流摘要，因此用户无需手动解析 JSON 也能选择下载质量。
PGC 和 intl 规划仍可能需要符合条件的账号或区域访问。当 intl 元数据返回 region-limit
payload 时，CLI 会把它报告为访问限制。配置后，PGC playurl 解析会回退到受限区域代理候选，
并在条目 JSON 中包含解析器诊断。

## 播放请求规格

当另一个服务需要用于流式播放或缓存的选中媒体请求规格时，使用 `playback`：

```bash
bbdown playback av170001 --json
bbdown --playurl-mode tv playback av170001 --json
bbdown --playurl-mode app playback av170001 --json
bbdown playback ss26801 --select latest --json
bbdown playback fav456 --select 1,3-5 --json
```

该命令会解析与 `plan` 相同的选中条目，然后输出 `PlaybackPlan` JSON。每个 variant 包含
DASH 视频/音频请求规格，或 FLV segment 规格，其中有主 URL、备用 URL、headers、mime type、
codec、码率、尺寸、时长、大小、cache-key metadata，以及面向 AVPlayer 的 selection hints；
这些 hints 包含已知时的 exact codec 字符串、codec family 和 `format_key`。playback entry 还包含
codec/mime-compatible ABR groups，每个 DASH variant 会指回自己的 group 和低到高排序的
level index，方便下游 cache/player service 在切换兼容 level 时保留已经缓存的媒体对象。
这是只读规划表面：它不会下载媒体、启动播放器、创建 HLS playlist、serve segments 或注册完成 artifact。下游
cache/player service 负责这些运行时部分。当下游集成需要来自 BBDown-compatible TV HTTP
playurl 端点的媒体请求规格时，可以使用 `--playurl-mode tv` 或 `BBDOWN_PLAYURL_MODE=tv`。
TV mode 适用于普通视频和 PGC 分集，使用 `auth login-tv` 保存的 TV 专用 access key，并可通过
`--tv-api-base` / `BBDOWN_TV_API_BASE` 指向 mock 或代理。
当下游集成需要来自 BBDown-compatible APP gRPC playurl 端点的媒体请求规格时，可以使用
`--playurl-mode app` 或 `BBDOWN_PLAYURL_MODE=app`。APP mode 适用于普通视频和 PGC 分集，
会优先使用 Bilibili main/BALH 通用 access key，再回退到已保存的 TV access key；如果当前
profile 把通用 key 标记为 `bili_intl_oauth2`，或者 profile 来自旧版扁平 credential file 而没有
provider metadata，APP mode 会优先使用 TV key，只有没有 TV key 时才回退到该通用 key。mock 或代理可通过 `--app-grpc-base` / `BBDOWN_APP_GRPC_BASE` 和
`--app-pgc-grpc-base` / `BBDOWN_APP_PGC_GRPC_BASE` 配置；普通视频和 PGC APP 默认都使用
`https://grpc.biliapi.net`。PGC APP gRPC restricted 或 preview-only
信号仍会回退到已配置的 restricted-area HTTP playurl proxy；
信号可以来自区域限制消息、APP permission-denied gRPC status 或 PGC response-body metadata。
proxy fallback URL 只会使用通用导入 access
key，不会转发 TV 专用 token。解析器会同时检查 initial headers 和 trailing metadata 里的非零
gRPC status。APP DASH 的分辨率和帧率 metadata 会保留到 playback JSON。如果 APP 响应返回多
个 legacy FLV 分段清晰度，只会暴露最高质量的一组 segment，避免 downloader 和 playback JSON 混合不
同清晰度的分段。

## 下载

使用 `download` 解析计划并写入文件：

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

默认情况下，命令会为每个条目下载第一组完整 DASH 视频/音频。先使用 `bbdown plan` 查看可
用 id，再传入 `--video-quality <ID>` 或 `--audio-quality <ID>` 选择特定 DASH 视频或音频流。
传入 `--audio-language <LANG>` 可以选择第一条 `language` 或 `language_doc` 与请求值大小写
不敏感匹配的 DASH 音频流；当上游暴露多条重复 id 的语言音轨时，它也可以和
`--audio-quality` 组合使用。请求的 id 或语言必须存在于该条目的 plan 中；否则命令会报告可
用 id 或语言，并在写入媒体前失败。显式 stream selection 会写入 archive content key，因此
不同清晰度或音频语言的下载不会互相覆盖 archive 记录。当 DASH 媒体不完整而 legacy FLV
`durl` 分段可用时，会改为下载这些分段。显式 stream selection 要求 DASH 媒体，因此会禁用
该条目的 FLV 回退。如果两种形态都不完整，下载会在写入媒体前失败。
传入 `--progress-json` 会把 `DownloadProgressEvent` 以 JSON Lines 写到 stderr，同时保留
stdout 上的普通人类输出或 `--json` report。事件覆盖 plan 开始/完成、条目开始/完成、文件
开始/chunk/完成/失败、传输字节和传输诊断事件、mux 开始/完成/失败，以及 plan 完成/失败/取消，因此 wrapper 可以
流式展示进度，而不需要抓取最终 report。每个 JSON object 使用 snake_case `type` tag，例如
`file_progress`、`file_failed` 或 `plan_cancelled`；路径会序列化为字符串。失败时 stderr
可能同时包含 JSON Lines 和最终 CLI 错误行，因此 wrapper 应只解析 JSON object 行。按下
`Ctrl-C` 会请求 graceful cancellation：命令以非零状态退出，启用 `--progress-json` 时发出
`plan_cancelled`，删除新创建的部分文件，把续传文件回滚到本次尝试前的大小，并保留已经完
成的条目。再次按下 `Ctrl-C` 会强制进程立即退出。当 CLI 正在等待交互式 archive duplicate
提示输入时，`Ctrl-C` 会立即以 130 退出；非交互 wrapper 应传入 `--on-duplicate`。

已发布的 `0.9.0` 会发出 `transfer_bytes_received` 和
`transfer_diagnostic` 事件。前者逐块报告 reqwest 交付给应用并由应用消费的 HTTP 响应体，在
状态码和 header 检查后、响应体长度校验及写文件前发出；尚未读取就被拒绝的响应体计为 0。计数受客户端透明内容解码配置影响，
所以它不是压缩实体字节数，也不是全部网络传输流量。汇总已消费的响应体字节时累加
`bytes_delta`；`bytes_received` 是单个请求的累计水位，不能再当增量累加。这些值不是已写入文件的字节数。
整文件 HTTP 错误响应（例如 404 或 500）在消费响应体前被拒绝时，终态 reason 为 `invalid_response`，且该请求的
`bytes_received` 为 0。
字节事件的 `request_id` 只在一次文件传输操作内唯一。诊断事件的 request ID 和 phase 字段可为空，
因为部分结果属于整个操作而不是某个请求。`transfer_diagnostic` 使用类型化信息报告候选选中/排除、
计划重试、整文件回退和请求结果，不包含原始 URL 或上游错误文本。范围包括文件响应（含媒体和
旁路文件）及 CDN 探测/Range 请求，不包括 metadata、playurl 或 authentication API 请求。
候选选中只表示通过兼容性预检，不能证明整个表示的内容相同。phase 标识自动探测、分片探测、
Range 分片、整文件请求或独立探测。取消可能导致请求没有终态诊断，但此前发出的字节
事件仍有效。这些事件包含在已发布的 `0.9.0` crate 中。
分片候选选中/排除会在全部候选探测结束后作为操作级诊断发出，`request_id` 为 `null`、phase 为
`shard_probe`；它们不会复用已发出探测完成事件的请求 ID。即使没有可兼容的候选组、传输随后回退，
phase 仍是 `shard_probe`。host label 只包含解析出的 host 和可选端口，不包含 URL path、query 或
credentials。探测超时使用 `timed_out`；span/探测失败使用 `probe_failed`，只有显式总大小不匹配才使用
`size_mismatch`。字节增量仍只统计实际消费的 chunk。续传响应体的 `incomplete_body`/`oversized_body` 分类优先
采用 `Content-Range` 声明的 span；没有该 span 时采用文件剩余预期长度。此诊断分类不会放宽现有响应长度
校验或续传回滚规则。
仅 scheme 不同的候选使用 `scheme_mismatch`；只有实际 path 或 query 不同时才使用
`path_query_mismatch`。这些 reason 描述既有的 same-scheme 兼容策略，不会改变候选兼容规则。对于整文件请求，
成功的 `request_finished` 诊断会先于 `file_completed` 发出；只有响应体已读完并 flush、长度校验通过且必要的
文件替换成功后，才会报告成功。HTTP 416 表示续传内容已完整时，也使用同一完成路径，避免重复成功诊断。
以失败或取消结束的文件操作不会发出 `file_completed`；取消或 drop 仍可能没有请求终态诊断。

`--progress-json` 输出示例：

```json
{"type":"file_progress","entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","bytes_delta":1048576,"bytes_written":1048576,"resumed_from":0,"expected_size":5242880}
{"type":"file_failed","entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","attempt":1,"max_attempts":3,"error":"HTTP error: ..."}
{"type":"transfer_bytes_received","request_id":1,"entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","phase":"whole_file","host":"cdn.example:8443","bytes_delta":65536,"bytes_received":65536}
{"type":"transfer_diagnostic","request_id":1,"entry_index":1,"entry_title":"Main","kind":"video","path":"downloads/Mock video/P001-aid-170001-cid-2-Main/video-80-abcd.m4s","phase":"whole_file","host":"cdn.example:8443","diagnostic":{"event":"request_finished","outcome":{"status":"succeeded"},"bytes_received":65536}}
{"type":"plan_failed","title":"Mock video","output_dir":"downloads/Mock video","completed_entries":0,"error":"HTTP error: ..."}
{"type":"plan_cancelled","title":"Mock video","output_dir":"downloads/Mock video","completed_entries":0,"error":"download cancelled by Ctrl-C"}
```
当计划中存在对应 URL 时，封面、字幕和弹幕旁路文件默认启用。分别使用 `--no-cover`、
`--no-subtitles` 和 `--no-danmaku` 关闭。
弹幕旁路文件默认写为 XML。使用 `--danmaku-format ass` 可只生成 `danmaku.ass`，或使用
`--danmaku-format xml,ass` 同时保留 `danmaku.xml` 和 `danmaku.ass`。
使用 `--subtitle-ai include|prefer-non-ai|exclude-ai|only-ai` 可以保留全部 AI 生成字幕、
在同语言存在人工字幕时跳过 AI 字幕、完全排除 AI 字幕，或只下载 AI 字幕。非默认 subtitle
AI policy 会写入 archive key，因此不同字幕旁路集合不会互相满足 duplicate preflight。
例如，`bbdown download BV1LwyLzAE9x --only subtitle --subtitle-ai only-ai` 只下载 AI 字幕轨道。
Bilibili 可能需要登录后才返回这些轨道。Bilibili 返回的无扩展名 AI 字幕 JSON 会保存为 `.json` 文件。

使用 `--only video`、`--only audio`、`--only subtitle`、`--only danmaku` 或
`--only cover` 可让每个计划条目只写入一种输出。`video` 和 `audio` 模式选择 DASH stream，
并接受对应质量参数；`subtitle`、`danmaku` 和 `cover` 模式不要求媒体 stream，并会拒绝媒
体质量参数。single-output 模式即使没有传入 `--no-mux` 也会跳过 mux。
使用 `--archive-file` 时，single-output 记录会和完整下载分开跟踪，因此 cover-only 或
audio-only 运行不会把完整媒体下载标记成已完成。
ASS-only 和 multi-format 弹幕输出也会与 XML-only 弹幕输出分开记录。

使用 `--output-template`、`--entry-template` 和 `--mux-template` 可定制输出根目录名、每个
条目的目录名，以及 mux 后文件名 stem。模板会渲染为单个文件系统组件，并在 placeholder
展开后清洗；它们不是子目录路径。输出模板可使用 `{title}` 和 `{entry_count}`。条目和 mux
模板可使用 `{title}`、`{entry_title}` 或 `{page_title}`、`{index}` 或 `{page}`、`{aid}`、
`{bvid}`、`{cid}`、`{epid}` 和 `{content_id}`。数字 placeholder 支持 `{index:03}` 或
`{entry_count:02}` 这样的补零格式。使用 `{{` 和 `}}` 表示字面大括号。媒体、封面、字幕和
弹幕旁路文件名保持稳定，因此续传目标、重复字幕轨道和归档记录都更可预测。条目模板必须
为每个选中的条目渲染出唯一目录名；如果分 P 标题可能重复，请加入 `{index}` 或
`{content_id}`。

CLI 只对 DASH 和 FLV 媒体候选应用 media-host 策略；封面、字幕和弹幕旁路 URL 保持不变。
默认情况下，CLI 会把带显式端口的非本地媒体 URL、host 名包含 `pcdn` / `mcdn` 的 URL，或
Akamai host 视为类似 PCDN 的候选，并把这些候选改写到内置 BBDown fallback host。localhost
和私网 host 会被保留，因此 mock server 和私有代理不会被误改写。使用 `--allow-pcdn` 可保
留原始 PCDN-like 媒体候选；使用 `--upos-host <HOST>` 可把全部 DASH/FLV 媒体候选改写到
指定 host 或 host:port；使用 `--force-replace-host` 可把全部 DASH/FLV 媒体候选改写到
fallback host，即使它们并不像 PCDN。存在 `--upos-host` 时，它优先于 PCDN 设置。

可重复指定 `--cdn-host <HOST>`，为每个媒体 URL 按顺序尝试一组 host，再回退到已有策略；
`--cdn-host` 不能与 `--upos-host` 同时使用。添加 `--cdn-probe` 后，程序会用经过校验的
HTTP 字节范围请求测速，最多探测 8 个媒体候选，每个最多读取 64 KiB，并按实测吞吐量优先尝试
测速成功的候选。无法探测的候选仍保留为下载回退地址。如果媒体计划未提供大小，会先用有界的
`bytes=0-0` 请求发现总长度。示例：

```sh
bbdown download av170001 --cdn-host edge-a.example --cdn-host edge-b.example --cdn-probe --cdn-parallel 4
```

`bbdown cdn list` 可查看随程序附带的 CCB 地区和 host 数量，添加 `--region overseas` 可列出
该地区的具体 host。使用 `--cdn-preset <REGION>` 明确选择一个地区；`overseas` 是目录中
`海外` 的别名。预置项只是候选列表，不代表每个 host
都能接受某条签名媒体 URL。若想在完整下载前查看当前 Range 可用性和样本吞吐量，可用公开视频运行
`bbdown cdn probe <VIDEO> --preset overseas`。每次最多探测 8 个 host；用 `--offset <N>`
查看后续条目。输出不会打印签名媒体 URL 的 query。

普通顺序下载使用预置时，先尝试一个预置 CDN host，再尝试 donor 的常规媒体候选；其他预置 host
仍可在后续失败时回退使用。常规候选仍遵守 `--allow-pcdn` 和 host 替换策略。可选测速会重新排列
前 8 个候选，但不会把整个地区目录都排在 donor 路由前。

例如：

```sh
bbdown cdn list --region overseas
bbdown cdn probe https://www.bilibili.com/video/BV1QtjA6BEB8/ --preset overseas
bbdown download https://www.bilibili.com/video/BV1QtjA6BEB8/ --cdn-preset overseas --cdn-probe --cdn-parallel 4
```

`--cdn-parallel` 接受 2 到 8，默认值为 1（关闭并行传输）。即使只有一个兼容候选 host，
显式启用后也可并发发送 Range 请求；若有多个候选通过兼容性检查，则可使用多 host 分片。
测速和并行媒体传输只作用于
DASH/FLV 媒体，要求服务器返回有效字节范围和一致的总长度；不会改动封面、字幕和弹幕旁路文件。
已有部分文件仍走常规续传路径，不会因测速改变候选顺序；符号链接、有多个硬链接或特殊文件目标
走常规下载路径。Unix 上的 `--no-resume` 可对已有单链接普通文件从头分片；非 Unix 平台对已有文件
保守地使用常规路径。分片只混用签名 URL 的
路径与 query 相同、总大小及起始样本一致的
候选；每个分片只从选中的一个 CDN 下载，并先写入临时文件。下载器会校验每个 Range 响应，失败时
回退到常规候选下载。起始样本与大小一致不能证明后续字节完全相同；这一加速模式不做完整内容逐字节
对照。如果边缘节点在样本之后提供不同版本，完成的文件可能无声地混入不同版本的分片。测速和并行传输
不保证一定提速；改写 host 也不能证明另一 CDN 能接受签名 URL。测速诊断不会
记录签名 URL 的 query 字符串。加上 `--progress-json` 后，只有完整分片文件成功发布，才会为各
分片产生 `cdn_shard_completed` 事件，包含来源 `host` 和 `bytes`；按 host 汇总即可核对最终文件
的实际供数分布。失败分片暂存文件中被丢弃的字节不会报告为进度。该事件不含签名 URL 的路径或 query。

### 复跑可选的实时 CDN 基准

参见 [CDN 基准测量说明](https://github.com/Joey-Project/BBDown-rust/blob/master/docs/cdn-benchmark.zh-CN.md)，了解已读取响应正文、已发布分片字节数和当前样本
限制之间的区别。

`crates/bbdown/tests/cdn_benchmark.rs` 中的 ignored 集成测试只有显式运行时才会发起公开
HTTP 请求。每次调用只解析一个指定的公开视频样本，并比较固定 host 顺序基线、同 host 四路
Range，以及多 host 四路 Range。每组使用独立输出目录，关闭续传和封装，并执行一次普通媒体下载尝试；
Range 场景仍可产生分片重试和整文件回退诊断。媒体上限为 256 MiB，重复次数为 1 到 3，最多四个候选
host，每个下载请求超时为 300 秒。若计划未提供大小，
则只对 donor host 执行一次最多 64 KiB 的共享探测，期限为五秒。覆盖样本解析和所有重复运行的总期限为
45 分钟；整轮正文和观察请求 ID 上限分别为 3 GiB 和 16,384，清理宽限期为五秒。超限或在途响应块
可能使正文用量超过上限，取消和清理也可能延长总耗时；这些限制不封顶 wire 流量。在仓库根目录运行，
例如：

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

对大文件需单独再运行一次，将 URL 和样本标签改为 `BV1QtjA6BEB8`。将
`BBDOWN_CDN_BENCHMARK_ORDER_OFFSET` 设为 0、1 或 2，可分别指定基线、同 host Range 或多
host Range 作为首组；每次重复都会继续轮换顺序。每条 JSON 记录包含顺序、
`started_at_epoch_ms`、`fixed_host`、`candidate_hosts`、`request_timeout_secs`、大小来源与探测耗时、输出
SHA-256、各 host 已发布的分片字节数、`transfer_bytes_by_host_phase` 和
`transfer_activity_by_host_phase`、观察到的请求 ID 和已结束请求结果、传输诊断、预算计数、回退状态和
有效性原因。字节和活动时间字段只覆盖当前组。需要时，共享大小探测会在每条记录的独立
`size_probe_transfer_*` 字段中重复展示，但不计入组总量；汇总多条记录时不要重复相加，整轮预算只计入
这次共享探测一次。任一组三组比较无效时，测试会以非零状态退出：输出大小和摘要必须一致；两个 Range
组必须恰好发布声明的总字节数且没有整文件回退；多 host 组必须实际使用至少两个 host。小文件可能无法
达到请求的并发数：1,644,777 字节样本只有两个 1 MiB 分片，因此四路模式最多实际使用两路。

传输字节字段按 host 和 phase 统计应用读取并解码的媒体响应正文，包括探测和失败请求的正文；不包括
API/身份认证正文、HTTP headers 或传输层 framing，因此不是 wire bytes。`RequestFinished.bytes_received`
是请求累计字节的最终水位，不要和 `TransferBytesReceived.bytes_delta` 再相加。成功发布的
`cdn_shard_completed` 字节数是另一项统计。诊断会报告候选选择或排除、重试、回退和请求结果。正文或诊断
事件中观察到的请求 ID 只是下界，因为没有请求开始事件；已结束结果另行报告。
`transfer_activity_by_host_phase` 和 `observed_at_elapsed_ms` 表示相对 collector 起点观察到正文或带 phase
诊断事件的时间，不含建连及响应头等待，所以不是完整请求时延，并发 host 的时间跨度不能相加。输出 SHA-256
相同能证明本次输出样本相同，但大小和起始采样相同不能证明不同 host 提供的是同一份完整文件。
已完成的对比覆盖两种媒体大小、两个较短的上午时段，共有 18 次成功下载。结果随 host、大小和
时间变化，无法证明稳定提速、全天或多地点性能分布，也不能据此确定默认路由策略。本可选基准
只请求公开视频，不需要凭据。

下面描述的是 BBDown 下载流程，不是浏览器播放流程。图中包含可选的受限区域 PGC 解析回退、CDN
选择、传输以及可选封装：

```mermaid
flowchart TD
    A[输入视频或剧集] --> B[通过官方媒体接口解析媒体地址]
    B -->|PGC 区域受限且已配置代理| C[尝试选定的 BiliRoaming 兼容解析服务]
    B -->|解析成功| D[使用选定画质的媒体地址]
    C --> D
    D --> E[原始和备用地址加上所选 CDN host]
    E --> F{启用 --cdn-probe 或 --cdn-parallel 大于 1?}
    F -->|是| G[探测最多 8 个候选：每个最多采样 64 KiB]
    F -->|否| H[保留已配置的候选顺序]
    G --> I{已启用并行、媒体符合条件且至少有 1 个兼容 CDN host?}
    H --> J[常规下载或续传]
    I -->|是| K[先采样 16 KiB 检查兼容性，再用 2–8 路下载 1 MiB 分片；多个 host 符合条件时才跨 CDN]
    I -->|否| J
    K -->|可恢复的失败| J
    K -->|已取消或目标错误不可恢复| X[报错停止]
    J --> L[媒体下载完成]
    K --> L
    L --> M{是否请求封装?}
    M -->|是| N[可选的音视频封装]
    M -->|否| O[下载后的媒体文件]
```

媒体计划未提供大小时，候选测速会先请求 `bytes=0-0` 获取总长度，再采样 `bytes=1-65535`；两次
请求合计最多读取 64 KiB，短媒体会更少。分片传输另有 16 KiB 兼容性采样；不符合分片条件或分片
失败可恢复时会回退到常规下载。

下载默认通过 HTTP range 请求续传部分文件，并在计划提供信息时校验 `Content-Range` 和声
明媒体大小。使用 `--no-resume` 可强制重新写入；失败的新写入会保留已有目标。如果服务器
忽略续传 range，旧 partial 会在临时完整重试通过可用长度校验后被替换；没有长度信号时，
完整重试会被拒绝，从而保留已有文件。重试行为由 `--retry-attempts` 和
`--retry-backoff-ms` 限定。条目目录包含内容身份，DASH 媒体文件名包含流元数据身份，因此
同标题视频和不同 codec 变体不会共享同一个续传目标。没有写入任何字节却完成的媒体下载会
被拒绝。

当调用方需要重复预检查和已完成下载的持久记录时，使用 `--archive-file <path>`。归档是按
内容身份索引的本地 JSON 文件；它记录输出路径、条目 id、旁路文件路径、mux 输出路径和完
成时间戳，但不存储媒体 URL 或凭据。输出、旁路文件和 mux 路径会在记录时保存为绝对路径，
因此归档可以从另一个工作目录复用。条目身份使用稳定的 aid/cid 媒体 id，因此同一 PGC 分
集之后通过 BV/av URL 规划时，即便某种形式缺少 BVID，也仍能匹配。当计划内容 key、条目
身份或归档输出目录已经存在时，CLI 需要一个重复决策：

- `--on-duplicate replace` 会先删除已有的计划输出目录或文件，再重新下载，并替换指向该
  输出路径的陈旧归档记录。
- `--on-duplicate keep-both` 会写入下一个可用的带后缀输出目录，例如 `Mock video (2)`，
  并保留旧归档记录，包括旧输出目录已不在磁盘上的 archive-only 记录。
- `--on-duplicate cancel` 会在下载前停止，并在 `--json` 模式下输出
  `{"status":"canceled","preflight":...}`，以便自动化检查已有记录和输出冲突。

没有显式决策时，人类 TTY 模式会在 stderr 提示。`--json` 模式和非 TTY 模式永远不会提示；
它们会失败并提示传入 `--on-duplicate`。没有 `--archive-file` 时，下载行为不变，也不会进
行重复预检查。`--archive-file` 必须指向一个 JSON 文件路径，且不能与所选内容和重复决策的
输出目录重叠；对 `keep-both` 来说，检查应用于实际带后缀输出目录。如果 `--archive-file`
是符号链接，保存会更新符号链接目标，使多个调用方能够共享一份归档路径而不拆分历史。CLI
还会在保存归档前，根据 executor 报告的实际输出目录再次检查 archive-file 保护。

使用 `bbdown danmaku update <input> --archive-file <path>` 可以刷新已经有归档记录的条目
弹幕旁路文件。命令会解析当前输入和 selection，用稳定的 aid/cid 身份匹配归档条目，为每个
匹配条目下载最新 XML 弹幕 payload，并只把新的 `<d ...>...</d>` 弹幕 append-merge 到
`danmaku.xml`。已有弹幕保持原顺序，下载到的重复弹幕会被忽略；如果 XML 有 root close tag，
新增弹幕会插入到 close tag 前。随后命令会从合并后的 XML 重新生成所选派生格式，例如
`danmaku.ass`，并把更新后的旁路文件路径写回归档。

XML 始终是 canonical 更新目标，即使只请求 `--danmaku-format ass` 也会更新 XML；ASS 会从
合并后的 XML 重新生成。`--select` 沿用 `download` 的 selection 语法，因此批量输入可以按
输入类型更新单个 page、范围、`latest` 或 `all`。归档文件不能与被更新的旁路文件路径重叠；
`--json` 会输出 typed report，包含每个条目的已有、拉取和追加弹幕数量。

默认 `--update-policy legacy` 保持原有行为以兼容旧脚本。可选
`--update-policy preserve` 会保留 XML 历史，只追加与历史不匹配的新弹幕。优先使用有效的正十进制
`p[7]` 弹幕 id，并忽略前导零：id 相同即使拉取后的元数据或文本改变也视为已有；id 不同即使文本
相同也会追加。id 缺失、为零或格式无效时，使用完整 `p` 属性和解码后的文本回退匹配。只有无命名空间
或与 `<i>` 根元素同命名空间的 `<d>` 元素参与匹配和 ASS 渲染；已有 XML 中其他命名空间的元素作为
未知内容保留。追加节点会携带来自拉取文档的必要命名空间声明；相同根命名空间可以使用不同前缀或
默认声明，不同根命名空间之间的追加会失败。XML 仍是
canonical 来源。每次都会从完整合并 XML 重新生成所选 ASS，不保留旧 ASS 自定义样式或事件。如果
归档没有 XML 基线，旧 ASS 事件不作为历史，输出只根据本次拉取的 XML payload 生成。Strict 模式会把
所选旁路文件和 archive JSON 一起 stage 并发布；ASS 统计报告生成的事件数，与 XML 弹幕数分开。
替换和恢复已有文件时会保留其 Unix 权限位或可移植的只读设置。Windows 替换时会临时清除目标的
只读属性以完成删除，失败恢复时重新应用捕获的属性。检测到
错误时会保留原文件；如果回滚无法完成，会报告恢复文件位置。这不承诺多个文件之间具有崩溃或断电
原子性。对于 File Provider 等同步目录，请调用方协调 materialization 和并发写入。

```bash
bbdown danmaku update av170001 --archive-file downloads/archive.json \
  --danmaku-format xml,ass --update-policy preserve --json
```

`--request-timeout-seconds` 作用于 API 请求。媒体正文读取使用
`--download-idle-timeout-seconds`；传入 `0` 可禁用该 idle timeout。

`download` 默认用 `ffmpeg` 将媒体封装为 MP4。使用 `--mux-format mkv` 可输出 Matroska，
`--ffmpeg <path>` 可选择二进制，`--no-mux` 可直接保留下载的媒体文件。`--mux-format` 适用于启用封装的完整下载。
FFmpeg 直接复制媒体轨道到所选容器。重新封装时，BBDown 先写入并校验暂存文件，再替换成品。
当播放计划包含章节且启用 FFmpeg 封装时，BBDown 通过临时 ffmetadata 输入将章节写入成品文件。
JSON 下载报告的 `mux.chapter_count` 记录交给 FFmpeg 的章节数量。

## 凭据

当端点需要账号访问时，导入凭据：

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

没有输入标志时，密钥导入命令也会读取 `BBDOWN_COOKIE` 和 `BBDOWN_ACCESS_KEY`。使用
`--credential-file <path>` 可以把测试凭据与默认平台配置路径隔离。`auth login-access-key`
会打印 BiliPlus/BALH-compatible 授权 URL 和 `qr_payload`，然后从 `--stdin` 或 `--file` 读
取粘贴的 `balh-login-credentials:` message 或 callback URL/query，并保存得到的通用
intl/Bstar access key。它不会提供交互粘贴 prompt，因为终端 echo 可能把 token 值暴露在
scrollback 中；`--stdin` 必须来自 pipe 或 redirect，并会拒绝 terminal stdin；`--file` 也会
拒绝 terminal-backed path。命令不会隐式消费 stdin；pipe 或 redirect 必须显式传
`--stdin`。如果输入来自浏览器 `postMessage`，请使用 `--message-origin`，这样 CLI 会把
sender origin 与本次 login ticket 校验；可信的手工 callback URL/query 输入不需要该标志。
兼容 mock 或部署可以使用 `--auth-base` 和 `--callback-origin`。
单次命令需要选择非默认账号时，使用 `--credential-profile <name>`；需要把某个已存在 profile
或当前默认 profile 持久设为后续命令的默认账号时，使用 `auth switch <name>`。这个命令不会创建新的空
profile。
当 access-key callback 带有
`oauth_expires_at`、`expires_at` 或 `expires_in` 时，CLI 会把派生出的 lifecycle expiry
metadata 记录到当前选择的 credential profile 中；它也会记录是否出现过 refresh token，但不
会把 refresh token 值保存进 lifecycle metadata。当 callback 带有 refresh token 时，CLI 会在
同一个私有 credential file 的 `profile_secrets.<profile>.access_key.<provider>` 中单独保存
原始 refresh secret；这个明文 provider section 只供后续 token refresh 使用，并会在 status、
health、debug 和 JSON 命令输出中脱敏。自动化如果需要 profile-aware access-key
renewal decision，可以使用 `auth renew-access-key`。该命令会先按 `auth status` 相同的
lifecycle policy 评估当前选择的 profile；fresh credential 输出 `no_action` decision，missing、
unknown、stale、expiring、expired 或 `--force` credential 会输出 reauthorization decision 和
新的 BiliPlus/BALH ticket。使用 `--json` 时，事件顺序是 `decision`，需要重新授权时接着
`ticket`，如果 `--stdin` 或 `--file` 提供 callback data，则最后输出 `saved`。没有 callback
输入时，命令会在 ticket 后停止，让调用方自行渲染 URL 或 `qr_payload` 并收集浏览器 handoff。
decision 会包含 `automatic_refresh_readiness`；`metadata_only_refresh_token` 表示上一次
callback 在 provider secret 保存能力出现前报告过 refresh token；`ready` 表示当前所选 provider
已经保存 refresh secret、refresh provider，以及该 provider 需要的 keypair。当前选择的
access key 如果已经 expired、expiring、stale 或 unknown，且状态为 `ready`，同时用户没有传
`--force`、`--stdin` 或 `--file`，CLI 会先尝试 provider-specific automatic refresh。使用
`--json` 时，自动刷新成功会输出 `decision`、`refreshed` 和 `saved` 事件，仍不会打印原始
token。如果 refresh 失败，CLI 会输出 `refresh_failed`，然后回退到普通 authorization ticket，
这样调用方可以提示用户重新授权而不会丢掉旧 credential。如果另一个协作进程在 access-key 浏览器
handoff 保存前改变了当前选择的 profile name，或在较旧 refresh response 保存前改变了该
profile 的 credential / refresh-secret 状态，CLI 会输出 `refresh_skipped`，并带上
`reason=profile_changed`，同时保持当前 store 不变。直接运行的 `auth renew-access-key` /
`auth renew-web` / `auth renew-tv` 会把这种 stale save 视为刷新失败并以非零状态退出；media
preflight 会重新评估当前 profile 后再决定是否继续。
WEB QR 和 TV QR login 也可能返回 refresh token。CLI 会把这些值作为明文 selected-profile
secret 保存到 `profile_secrets.<profile>.cookie` 和
`profile_secrets.<profile>.tv_access_key`，lifecycle metadata 只保存来源、获取时间、可选过期
时间以及 refresh token 是否出现。使用 `auth renew-web` 可以刷新已保存的 WEB cookie；
使用 `auth renew-tv` 可以刷新已保存的 TV token。带 `--json` 时，这两个命令会先输出
`decision` event，非交互刷新成功后输出 `refreshed` 和 `saved`。如果当前 profile 仍是 fresh，
只会输出 `no_action`；如果没有保存 refresh secret，则输出脱敏的 `refresh_failed` 并以非零状态退出，
不会进入交互登录流程。如果 Bilibili 表示当前 WEB cookie 暂时不需要 refresh，`auth renew-web --json`
会输出 `refresh_not_needed`，并且不会重写已存 credential 或 lifecycle 获取时间戳；它会记录新的
lifecycle 检查时间，避免后续 preflight 反复把同一个已确认 cookie 判为 stale。已保存 WEB/TV
refresh 的服务端失败也会输出 `refresh_failed` 并以非零状态退出，因为这两个命令没有交互式回退流程。
所有 credential import、access-key login
和 access-key renewal 写入都是 selected-profile update：CLI 会在协作 credential-store lock 内
重新读取最新 profile document，只 merge 当前选择的 profile，然后写回私有文件。其它 profile、
无关 credential kind，以及另一个协作进程刚更新的 provider refresh secret 都会保留。被中断的
credential 写入留下、且可以确认 owner 进程已退出的 stale lock file，以及旧式没有 owner-pid
metadata 的 lock，会在一个较短恢复窗口后自动接管；仍在运行或无法确认是否退出的 owner 不会被接管。每次写入都会在临时文件
写入完成后、真正替换 credential file 前，校验自己的 lock token 仍然有效；lock 获取和 stale
reclaim 会用同一个 companion guard 串行化，释放 lock 前也会校验同一个 token，因此仍在运行的
writer 不会在被接管后覆盖较新的 store，也不会删掉新 writer 的 lock。
`plan`、`playback` 或 `download`
可以配合全局 `--credential-preflight warn|fail|renew`，在解析 media stream 前检查当前选择的
profile。preflight 会按 request path 推导所需 credential：WEB playurl 把 cookie 视为
optional，所以匿名公开视频仍可工作；stale optional WEB playurl cookie metadata 只会 warning，
不会阻断。history、watch-later 和 following 这类账号级 feed 输入会在 resolver
访问已认证 API 之前要求 WEB cookie；公开的 space dynamic 页面可以匿名访问，不会加入
required-cookie preflight。TV playurl 要求 `tv_access_key`；APP playurl 接受通用
`access_key` 或 `tv_access_key` 任一可用，并按当前 profile 的 access-key provider 决定两者
都存在时的顺序：Bilibili main/BALH generic key 先于 TV key 检查；`bili_intl_oauth2` key 和没有
provider metadata 的旧版 profile 会让位给 TV key。
restricted-area proxy fallback 只会在当前输入可能触发 fallback 且已配置通用 `access_key` 时检查
该 token；缺失通用 key 不会阻断自带认证或允许匿名 fallback 的 restricted-area proxy URL。
有效且显式选择结果的 `search:<keyword>` 可能解析到 PGC，因此配置了代理且通用 key 存在时也会执行相同的
restricted-proxy preflight；缺失 key 仍为 optional，无效选择会先被拒绝，不会进入 credential preflight。
intl/Bstar episode 的 media 和 subtitle path 会要求官方 intl metadata、playurl 和 subtitle 请求实际使用的通用
`access_key`。cover-only 和 danmaku-only 的 intl episode download 会跳过这个 access-key
preflight，因为它们只需要 metadata 和 sidecar endpoint；如果 profile 里存在 access key，metadata
请求仍会带上它。短链会先解析为最终支持的 input kind，再做这个判断。intl/Bstar 和 PUGV/cheese
这类固定来源输入不会继承全局 TV/APP playurl credential requirement。
`download --only subtitle|danmaku|cover` 会跳过 TV/APP/restricted-proxy stream preflight，因为这些模式
不会解析 media stream。`warn` 会把 diagnostic 写到 stderr 并继续；`fail` 会在缺少 required credential 或相关
credential lifecycle metadata 不是 fresh 时，在网络 stream resolution 前中止；`renew` 会在
当前 profile metadata 不是 fresh 且保存了匹配 refresh secret 时，先尝试刷新当前选择的 WEB
cookie、TV `tv_access_key` 或通用 access-key credential。preflight
不会写 stdout，因此 `--json` 仍保持单个 JSON plan、playback plan 或 download report。
`download --progress-json` 会抑制 preflight 纯文本 diagnostic，但失败时最终 CLI error 行仍可能
写到 stderr；wrapper 应只解析 JSON object line。在 `renew` 模式下，缺失 required 的非
access-key credential 仍会阻止通用 access-key 自动刷新；任何缺失的 required credential
如果不是当前 refresh 能修复的对象，也会阻止无关 refresh 抢跑。但已存在且 lifecycle metadata
为 stale、expiring、expired 或 unknown 的 credential 如果有匹配 refresh secret，会先在请求前刷新；
否则不会阻止 refresh-ready 的通用 access key 刷新，后续实际请求仍会验证这些 credential 是否可用。
对 archive 下载，如果初次 plan 成功，
`renew` 会先完成已保存 credential 的 refresh 和 replanning，再进入 duplicate handling，让重复
决策基于刷新后的 plan。`--on-duplicate cancel` 仍会在媒体下载和 archive 写入前停止，但当
WEB/TV credential 可刷新时，可能调用 refresh endpoint 并更新已保存 credential。如果初次
archive planning 因类似 auth 的 credential 错误失败，即使本地 lifecycle metadata 仍认为该
key fresh，CLI 也会刷新 ready 的通用 access key 并重试一次 planning，然后才报告失败。可通过全局
`--credential-stale-after-seconds` 和 `--credential-expiring-within-seconds`，或等价的
`BBDOWN_CREDENTIAL_PREFLIGHT`、`BBDOWN_CREDENTIAL_STALE_AFTER_SECONDS` 和
`BBDOWN_CREDENTIAL_EXPIRING_WITHIN_SECONDS` 环境变量调整本地 lifecycle policy。
`auth login-web` 和 `auth login-tv` 会打印登录链接，并在空间足够的终端里显示二维码。设置 `NO_COLOR` 后也会显示。
终端空间不足时，可以放大窗口或用 `--qr-output login.svg` 保存到新的 SVG 文件。重定向输出或使用 `--json` 时也可以保存 SVG。
`auth login-web` 在扫码确认后保存 cookie。`auth login-tv` 保存 TV 专用 access key 供未来 TV/app 流程使
用，不会覆盖由通用 access-key 命令导入或获取的 intl/Bstar access key。使用 `--json` 时，
登录命令会打印换行分隔 JSON 事件：`ticket` 在轮询或 handoff 前包含登录 URL 和
`qr_payload`，`saved` 只包含脱敏后的凭据布尔值。当前 WEB 和 TV 登录流程中，`qr_payload`
与扫码 URL 相同，嵌入项目可以直接把它渲染成二维码。请把登录 URL、QR payload 和导出的二维码文件当成临
时登录密钥，因为它们包含登录 handoff 状态。状态输出或 `saved` JSON 事件不会打印 token
值。
WEB 和 TV 二维码登录会记录 lifecycle source 和获取时间；只有上游响应提供可靠过期字段时
才会记录 expiry。如果 QR polling 返回 refresh metadata，CLI 会把原始 refresh token 保存为
profile secret，供之后 `auth renew-web`、`auth renew-tv` 或 preflight renewal 使用；status 和
`saved` JSON output 不会暴露该值。

`auth status` 会保留旧的 selected-profile JSON 形态，只报告脱敏凭据布尔值；只含空白字符的
已保存 credential 会按 missing 报告。发送请求前会 trim 已保存 credential；trim 后为空的
值同样按 missing 处理。加
`--profiles` 后，会输出所选 credential profile 名称、每个返回 profile 是否为默认或当前选
中 profile、本地 lifecycle status、逐 credential lifecycle metadata，以及不含密钥的操作建
议。再加 `--all-profiles` 会报告所有已保存 profile；不加时，profile 输出只包含当前选中
profile。`--stale-after-seconds` 和 `--expiring-within-seconds` 可调整 status 与人类可读
health guidance 使用的本地 lifecycle policy。
`auth switch <name>` 会改变后续命令使用的默认账号；`--credential-profile <name>` 仍然只覆盖
当前进程选择的 profile。切换到当前默认 profile 是允许的 no-op，即使还没有保存任何 credential。

使用 `auth health` 可以在不暴露密钥值的情况下诊断已配置凭据。该命令会用 web nav 端点检
查 WEB cookie，并通过 OAuth info 端点把通用 `access_key` 与 TV `tv_access_key` 作为
signed `access_key` app query 值检查。JSON 输出是 typed report，会用 `kind` 表示凭据槽
位、用 `scope` 表示实际检查的消费场景，并按 probe 报告 `missing`、`valid`、`rejected` 或
`request_failed` 状态，只包含脱敏后的 API code/message。通用 token probe 当前覆盖
intl/Bstar scope，并使用 `--passport-base`；它不会证明同一 token 对所有 APP gRPC 或 proxy
消费者都可用。有 TV passport 覆盖时，TV token refresh 会跟随 `--tv-passport-poll-base`；
否则保留 `--passport-base` 兼容行为。TV token probe 使用 `--tv-passport-poll-base`；如果只提供
`--tv-passport-base`，poll base 会跟随该 TV 覆盖。
在人类可读输出中，如果已配置凭据已经 stale、expired、被上游 rejected，或健康检查请求失
败，`auth health` 也会打印 lifecycle/health guidance。使用 `auth health --all-profiles`
可以对所有已保存 profile 运行同样的网络探测。配合 `--json --all-profiles` 时，输出会在
同一个 `profiles` array 中包含每个 profile 的脱敏 lifecycle status、health report、紧凑
health summary 和 guidance，方便下游 UI 展示。

## 端点覆盖

CLI 接受端点覆盖，用于 mock 测试和未来解析链：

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

当前 intl 支持使用官方 intl 元数据/字幕端点，以及在配置 access key 时使用官方签名 intl
OGV playurl 端点。弹幕 XML 下载使用可配置的 comment 端点。WEB 二维码登录和通用 token
health probe 使用 `--passport-base`；Bilibili main OAuth2 access-key refresh 也使用
`--passport-base`。BiliIntl OAuth2 access-key refresh 使用 `--intl-passport-base`。main-provider
`bili_tv` refresh secret 会在提供 TV passport 覆盖时使用配置的 `--tv-passport-poll-base` 下的
TV OAuth refresh path，否则保留 `--passport-base` 兼容行为。
TV 二维码生成使用 `--tv-passport-base`；TV 二维码轮询
、TV token refresh 和 TV token health probe 使用 `--tv-passport-poll-base`。如果只提供
`--tv-passport-base`，CLI 会让 TV poll base 跟随该覆盖；没有 TV 覆盖时，TV token refresh 保留
`--passport-base` 兼容行为。对 split-host mock 或代理，请显式设置 `--tv-passport-poll-base`。
TV playurl mode 使用 `--tv-api-base`，它独立于服务 TV 二维码登录和 TV token refresh/health
的 TV passport host。
APP gRPC playurl mode 使用 `--app-grpc-base` 处理普通视频，使用 `--app-pgc-grpc-base` 处理
PGC 分集；两个 APP gRPC 默认值都使用 `https://grpc.biliapi.net`，并且独立于 WEB、TV 和
intl HTTP endpoint 覆盖。

## Live E2E 样例

`just live-e2e` 是面向真实 Bilibili 样例的本地专用验证门禁。它不是默认 CI 的一部分，因为
结果依赖网络、账号、token 和区域资格。该 recipe 需要仓库根目录存在被忽略的
`live-e2e.samples.json` manifest；请使用已跟踪的 `live-e2e.samples.example.json` 作为结构
参考。

manifest 可以用 `credential_file` 指向已有 legacy 扁平 BBDown 凭据、Telegram Video Downloader
扁平凭据或带版本的 BBDown CredentialStore。可选的 `credential_profile` 选择 CredentialStore
profile；case 单独设置的 `credential_file` 和 `credential_profile` 分别覆盖 manifest 对应字段，
省略 profile 时使用源存储的默认 profile。空/未知 profile、没有凭据文件却指定 profile，以及空或
损坏的显式存储都会报错；没有凭据来源或 profile 时仍允许匿名样例。可选
`access_key_file` 读取纯文本 access key；case 级文件会覆盖 manifest 级文件，且其 trim 后非空
的值会覆盖所选 profile 的通用 access key。
源凭据文件只读；测试 harness 会将选中的 cookie、通用 access key 和 TV access key 写入该
case 的临时凭据文件，不会复制其他 profile 或生命周期元数据。设置
`request_timeout_seconds`，并用与 CLI 相同的区域名配置受限代理候选。
`restricted_api_proxy_all_areas` 和 `restricted_area_proxy_all_areas` 会把每个列出的 URL 展
开为 `cn`、`th`、`hk` 和 `tw` 候选。每个 case 声明 `kind`、`url`、可选 `selection`、可选
受限区域提示、`info` 或 `plan` 等 action，以及预期 JSON 形态。测试框架会在运行真实
`bbdown` 二进制前移除 CLI 覆盖环境变量。未知 manifest 字段会被拒绝，因此拼错的 expectation
key 会快速失败，
而不是静默削弱 live 门禁。
使用 `allowed_plan_sources` 可以拒绝意外来源；当某个来源必须至少出现一次时，使用
`required_plan_sources`。对于依赖可变账号或区域资格的受限样例，case 可以设置
`allow_plan_error: true` 和 `plan_error_contains`：成功的 `plan` 仍必须匹配流断言，而受限
失败必须是 access-restricted failure，并包含列出的诊断片段。

### 匿名 PGC metadata 样例

`live-e2e.pgc-metadata.samples.example.json` 为 `ep664928`、`ss42513` 和 `md28338980` 提供仅执行
`info` 的 metadata 样例。它展示了 `pgc_metadata_service`：分集和 season 输入声明 `season`
capability，media 输入声明 `season` 与 `media-review`。样例要求返回同一个 58 集 season 及其正片分组。
其中 `.invalid` service URL 只是占位符；运行前应选择确实支持已声明 endpoint 和响应格式的服务。
完整 JSON 文档包含顶层 10 秒 timeout 和三个 case。每个 case 的 `expect.season` 会检查 `season_id`、
`media_id`、`min_episodes`、`selected_episode_ids`、`group_count`，以及按顺序排列的 `groups`（包含 kind、
title、source ID 和 episode ID）。case 可选设置 `pgc_metadata_service.max_response_bytes` 响应上限。

如需隔离运行，请在私有工作目录中准备专用的 `live-e2e.samples.json`，其中只包含这些 cases，保留
已有的 ignored manifest。构建测试 binary 后，从该私有目录运行 binary，并使用精确过滤器
`live_manifest_cases --ignored --exact`。`--no-run` 会打印可执行文件路径：

```bash
cargo test -p bbdown-cli --test live_e2e --locked --no-run
cd /path/to/private-run-directory
env CARGO_BIN_EXE_bbdown=/absolute/path/to/repo/target/debug/bbdown \
  /absolute/path/printed/by/cargo live_manifest_cases --ignored --exact
```

Cargo 通常会在运行 integration test 时提供 `CARGO_BIN_EXE_bbdown`；直接启动测试 binary 时，须像示例中那样
将它设为已构建的 CLI 可执行文件路径。将完整示例 JSON 文档复制为私有 manifest，并在运行前替换占位 service base。

这些样例只运行 `info`。metadata service 路由发送匿名请求，不跟随重定向，也不会回退到其它 metadata
endpoint；默认将每份解码后的响应正文限制为 8 MiB。这不能验证 playurl、播放、媒体访问或服务今后的可用性。

如需用精选受限剧集 `ep664928` 检查独立的 PGC Web playurl 路由，可运行下面的可选 API
测试。它从被忽略的 manifest 选择该剧集，需要一个香港 API 反代、Web cookie 和通用 access
key。如果 manifest 中的凭据路径已失效，可以设置 `BBDOWN_PGC_LIVE_CREDENTIAL_FILE` 替换凭据
来源；profile 仍按 case 级、manifest 级设置选择，两者均省略时才使用存储的默认 profile。
`OfficialOnly` 必须生成可播放的 `PgcWeb` 条目，或明
确返回区域限制；`ProxyOnly` 必须生成可播放的 `PgcProxy` 条目，且不尝试官方 playurl。
测试只规划播放，不下载媒体。Web cookie 会发往 Bilibili 官方接口；通用 access key 可能
发往选中的反代。

```bash
BBDOWN_PGC_LIVE_CREDENTIAL_FILE='/path/to/credentials.json' \
  cargo test -p bbdown-cli --test live_e2e live_pgc_web_playurl_routes_for_restricted_episode \
  --locked --offline -- --ignored --exact
```

## 受限区域代理

工具附带一份可选的历史公共解析服务器目录，但默认不会联系其中任何服务器。使用
`bbdown resolver list` 查看目录，使用 `--resolver <NAME>` 显式选择服务器；
`bbdown resolver probe <EPISODE> --server <NAME>` 会在运行时测试单个服务器，并报告是否实际
走过 PGC 代理路径。此命令会忽略其他已配置的代理候选，包括通过环境变量提供的代理。
全局 `--resolver` 选中的服务器会排在已有代理候选之前；若它失败，已有代理仍可回退使用。
目录中的服务器可能已不可用，也可能不兼容 API-path 路由。选择第三方服务器
后，该服务器可能收到剧集 ID、区域以及已导入的通用 access key。仍可使用已有标志配置自建代理。
PGC playurl 回退只会在官
方 PGC playurl 响应报告区域限制，或 APP gRPC mode 报告 permission-denied status /
preview-only PGC response-body 信号后尝试。其他官方失败（例如 VIP/paywall 错误、解析失
败或网络错误）会保留原错误，而不是尝试代理主机。

```bash
bbdown --restricted-area hk --restricted-area-proxy hk=https://proxy.example/playurl plan ep267851 --json
bbdown --restricted-api-proxy tw=https://proxy.example/bili/api plan ss26801 --select latest --json
# 自行部署且兼容 BiliRoaming 的 API-path 服务
bbdown --restricted-api-proxy hk=https://your-server.example/bili/api plan ep267851 --json
bbdown resolver list
bbdown --restricted-area hk resolver probe ep664928 --server atri
bbdown --restricted-area hk --resolver atri plan ep664928 --json
```

代理 spec 使用 `area=url` 或裸 URL。支持区域为 `cn`、`th`、`hk` 和 `tw`。裸 URL 是通用候
选。`--restricted-area <area>` 是一个提示，会把匹配候选移到最前。没有提示时，顺序为通用
候选、`cn`、`th`、`hk`、`tw`，并移除重复项。重复命令行代理标志在同一区域优先级内保留
声明顺序。当命令行和环境变量代理值同时存在时，先尝试命令行候选，再尝试环境 playurl 代
理，最后尝试环境 API-path 代理。每个来源组都会按区域提示、通用候选、固定区域顺序排序。

`--restricted-area-proxy` 面向 BBDown/BiliPlus 风格的 HTTP(S) playurl 代理端点，原 PGC
playurl 查询会发送到配置 URL。`--restricted-api-proxy` 面向镜像 `api.bilibili.com` 路径结
构的 HTTP(S) 代理，因此 CLI 会先调用该 base URL 下的 `/pgc/player/web/playurl`，以匹配常
见 BALH 风格 API 代理主机，然后对实现旧路径的 API 代理回退到
`/pgc/player/web/v2/playurl`。如果配置的 API proxy base URL 已经包含 query string，该
query 会在追加 PGC playurl 参数之前保留。代理响应可以包在 `data` / `result` 中，也可以返
回 helper 风格的顶层 `dash` / `durl`、`timelength` 和质量元数据；legacy 字符串状态字段
（例如 `result: "suee"`）会被容忍。两个标志都可以重复传入。
`BBDOWN_RESTRICTED_AREA_PROXY` 和 `BBDOWN_RESTRICTED_API_PROXY` 也接受逗号分隔列表。
自建 BiliRoaming-compatible 服务可把其 API 根路径配置为 `--restricted-api-proxy`；BBDown
会请求 `/pgc/player/web/playurl`，并提供 `area`、`ep_id` 和可选的通用 `access_key`。附带的
公共服务器名称不会被隐式选用；区域/账号资格和授权取决于上游及服务端，BBDown 不保证解析可用。
服务返回的签名媒体 URL 会原样交给下游下载器或播放器。

如果通过 `auth import-access-key` 导入了通用 access key，代理 playurl 请求会以
`access_key` 包含它。Bilibili cookie 不会转发到受限区域代理主机。解析器诊断会记录官方失
败和代理尝试，但 endpoint 字段会压缩到 URL origin，敏感错误消息值会被脱敏，因此不会打
印 token 值。
