[[English](README.md) | 简体中文]

# 版本说明

这个目录保存 Rust 重写版本的人类可读 release notes。GitHub Releases 仍然是下载 assets 和
自动生成 changelog 的来源；这里的文档总结各 source line 和已发布版本对用户与嵌入方的影响。

## 版本

- [v0.12.1](v0.12.1.zh-CN.md) 兼容空 PGC 索引响应中省略 `data.list` 或返回 `null` 的情况，使无匹配结果的筛选查询正常返回空页而不再报错。
- [v0.12.0](v0.12.0.zh-CN.md) 扩展番剧、纪录片与国创 PGC 索引筛选，修复混页过滤以保留上游分页游标，并新增类型化匿名 PGC 搜索（`BiliClient::search_pgc`）。
- [v0.11.5](v0.11.5.zh-CN.md) 新增可选的 B 站远程频道菜单，更新 Web 登录的 RSA 依赖，并在发布流程中禁用共享缓存。
- [v0.11.4](v0.11.4.zh-CN.md) 将 B 站官方无后缀 AI 字幕识别为 JSON，并将原始内容保存为 `.json`。旧下载计划中标为 `Unknown` 的同类字幕也适用。
- [v0.11.3](v0.11.3.zh-CN.md)：Web 和 TV 登录终端二维码、SVG 二维码输出、中英文 CLI 快速开始
  指南及依赖更新。
- [v0.11.2](v0.11.2.zh-CN.md) 修复 FFmpeg 暂存封装的格式选择，并新增可选 MKV 输出。
- [v0.11.1](v0.11.1.zh-CN.md)：capability 声明的 PGC metadata 路由、有界 UGC 合集解析、
  分区 metadata 与离线目录快照、公开弹幕 XML 解码和 ASS 渲染，以及 crates.io OIDC trusted publishing 工作流。
- [v0.11.0（2026-10-20 已发布；源码准备说明）](v0.11.0.zh-CN.md)：国内 PGC episode 分组、普通视频搜索、
  番剧/国创时间表、电影/电视剧分类索引、热门视频和全站排行榜 metadata。[GitHub Release](https://github.com/Joey-Project/BBDown-rust/releases/tag/v0.11.0)、
  [crates.io](https://crates.io/crates/bbdown-core/0.11.0)。
- [v0.10.0 源码准备（截至 2026-10-14 尚未发布）](v0.10.0.zh-CN.md)：单视频相关推荐、有界 metadata
  页面和 SpaceDynamic Cookie 初始化，以及扩展的可选 CDN 测量。
- [v0.9.0（截至 2026-10-14 已发布）](v0.9.0.zh-CN.md)：为 progress callback 和 CLI JSON 增加结构化
  CDN 传输诊断，并通过 WBI 签名个人空间动态 feed 请求及 offset 分页。

当前发布状态请查看
[GitHub Releases 官方页面](https://github.com/Joey-Project/BBDown-rust/releases)。

- [v0.8.0（已发布）](v0.8.0.zh-CN.md)：可选的弹幕保留更新模式会保留 XML 历史，并从合并后
  的 XML 重新生成选定的 ASS 文件；所选附加文件与归档变更会先暂存，再成组发布。旧 ASS 中
  手动添加的样式和弹幕事件不会保留。

- [v0.7.0](v0.7.0.zh-CN.md)：可选 CDN host 选择、限额探测、并行 Range 传输、内置网络目录
  和独立的 PGC Web playurl 路由。
- [v0.6.0](v0.6.0.zh-CN.md)：credential lifecycle integration，包括 profile status、
  provider-aware access-key refresh、credential preflight 和更安全的 multi-account updates。
- [v0.5.0](v0.5.0.zh-CN.md)：downloader 和 embedding polish，包括 progress callback、
  cancellation、章节 metadata、音频语言选择和 AI 字幕筛选。
- [v0.4.0](v0.4.0.zh-CN.md)：credential lifecycle 基础、credential profiles、
  access-key 登录和 append-only 弹幕更新工作流。
- [v0.3.0](v0.3.0.zh-CN.md)：历史记录、关注/动态 feed、首页推荐和稍后再看的 feed/list
  解析。
- [v0.2.0](v0.2.0.zh-CN.md)：BBDown parity 扩展，包括批量输入、sidecars、单独下载模式、
  host controls、playback request planning 和 APP/TV playurl modes。
- [v0.1.0](v0.1.0.zh-CN.md)：首个受保护发布版本，包含 crate/CLI 基础、规划、下载、
  restricted-area proxy fallback、live e2e、archive duplicate handling、双语文档和 release
  automation。
