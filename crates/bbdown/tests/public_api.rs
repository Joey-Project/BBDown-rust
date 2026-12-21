use bbdown_core::{
    BiliClient, CategoryCatalog, CategoryCatalogEntry, CategoryVideoQuery, CategoryVideoStats,
    ChannelMenu, ChannelMenuEntry, ChannelMenuOptions, ClientConfig, CredentialHealthSummaryStatus,
    CredentialKind, CredentialLifecycleMetadata, CredentialLifecyclePolicy,
    CredentialLifecycleSource, CredentialLifecycleStatus, CredentialPreflightMode,
    CredentialPreflightReport, CredentialProfileMetadata, CredentialProfiles,
    DEFAULT_CATEGORY_VIDEO_BATCH_SIZE, DEFAULT_CATEGORY_VIDEO_MAX_RESPONSE_BYTES,
    DEFAULT_CHANNEL_MENU_MAX_RESPONSE_BYTES, DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES,
    DEFAULT_UGC_COLLECTION_RESOLVE_MAX_EXPANDED_PAGES,
    DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RAW_ARCHIVES, DEFAULT_UGC_COLLECTION_RESOLVE_MAX_REQUESTS,
    DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RESPONSE_BYTES,
    DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RESULT_BYTES, DanmakuUpdateOptions, DanmakuUpdatePolicy,
    DownloadCancellationToken, DownloadOptions, DownloadProgressEvent, DownloadProgressSink,
    DownloadReportSummary, Input, MAX_UGC_COLLECTION_RESOLVE_EXPANDED_PAGES,
    MAX_UGC_COLLECTION_RESOLVE_RAW_ARCHIVES, MAX_UGC_COLLECTION_RESOLVE_REQUESTS,
    MAX_UGC_COLLECTION_RESOLVE_RESPONSE_BYTES, MAX_UGC_COLLECTION_RESOLVE_RESULT_BYTES,
    MetadataPageOptions, NoopDownloadProgress, POPULAR_VIDEO_MAX_PAGE_SIZE,
    PgcIndexFilterSelection, PgcIndexKind, PgcIndexOrder, PgcIndexQuery, PgcIndexSort,
    PgcTimetable, PgcTimetableDay, PgcTimetableEpisode, PgcTimetableKind, PlayurlMode,
    PopularVideoQuery, PopularVideoStats, RankingVideoOptions, RestrictedAreaConfig,
    SeasonEpisodeGroup, SeasonEpisodeGroupKind, StreamSelection, SubtitleAiPolicy,
    UgcCollectionKind, UgcCollectionReference, UgcCollectionResolveOptions, VideoCollectionKind,
    category_catalog,
};
use std::num::NonZeroUsize;
use std::path::PathBuf;

#[test]
fn embedding_surface_is_reexported() -> anyhow::Result<()> {
    fn accepts_progress_sink(_sink: &dyn DownloadProgressSink) {}

    let _client = BiliClient::new(ClientConfig::default());
    let collection_reference = UgcCollectionReference {
        id: 167_822,
        kind: UgcCollectionKind::Collection,
        owner_mid: 210_798,
        title: "Example collection".to_owned(),
        description: "Example description".to_owned(),
        cover_url: None,
        item_count: 1,
    };
    assert_eq!(
        collection_reference.as_input(),
        Input::SpaceCollectionList {
            list_id: 167_822,
            owner_mid: 210_798,
        }
    );
    let related_input = Input::parse("related:av170001")?;
    assert_eq!(related_input, Input::RelatedRecommendations(170_001));
    assert_eq!(related_input.aid_hint()?, None);
    let metadata_options = MetadataPageOptions::default()
        .with_max_items(NonZeroUsize::MIN)
        .with_max_source_items(NonZeroUsize::MIN)
        .with_max_requests(NonZeroUsize::MIN);
    assert_eq!(metadata_options.max_items, NonZeroUsize::MIN);
    assert_eq!(metadata_options.max_source_items, NonZeroUsize::MIN);
    assert_eq!(metadata_options.max_requests, NonZeroUsize::MIN);
    assert!(metadata_options.cursor.is_none());
    assert_eq!(
        serde_json::to_value(VideoCollectionKind::RelatedRecommendation)?,
        serde_json::json!("related_recommendation")
    );
    let _options = DownloadOptions::new("downloads")
        .with_stream_selection(StreamSelection::audio_language("Japanese"))
        .with_subtitles(true)
        .with_subtitle_ai_policy(SubtitleAiPolicy::PreferNonAi);
    let update_options =
        DanmakuUpdateOptions::default().with_update_policy(DanmakuUpdatePolicy::Preserve);
    assert_eq!(update_options.update_policy, DanmakuUpdatePolicy::Preserve);
    let _summary = DownloadReportSummary::default();

    let cancellation = DownloadCancellationToken::new();
    cancellation.cancel_with_reason("stopped by test");
    assert!(cancellation.cancelled_error().is_cancelled());

    let event = DownloadProgressEvent::PlanCancelled {
        title: "example".to_owned(),
        output_dir: PathBuf::from("downloads"),
        completed_entries: 0,
        error: "stopped by test".to_owned(),
    };
    let sink = NoopDownloadProgress;
    sink.on_download_progress(&event);
    accepts_progress_sink(&sink);

    let mut credential_metadata = CredentialProfileMetadata::default();
    credential_metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_refresh_token_present(true),
    );
    assert!(
        credential_metadata
            .credential(CredentialKind::AccessKey)
            .is_some()
    );

    let lifecycle_policy = CredentialLifecyclePolicy::at_unix_millis(1_700_000_000_000);
    let profiles = CredentialProfiles::default();
    let lifecycle_status = profiles.profile_lifecycle_status("default", &lifecycle_policy)?;
    assert_eq!(lifecycle_status.status, CredentialLifecycleStatus::Missing);
    let preflight = CredentialPreflightReport::from_client_context(
        CredentialPreflightMode::Warn,
        &lifecycle_status,
        PlayurlMode::Web,
        &RestrictedAreaConfig::default(),
    );
    assert!(!preflight.has_blocking_issues());

    let health_status = CredentialHealthSummaryStatus::Unknown;
    assert_eq!(format!("{health_status:?}"), "Unknown");
    Ok(())
}

#[test]
fn ugc_collection_limits_are_reexported() {
    let options = UgcCollectionResolveOptions::default();
    assert_eq!(
        options.max_response_bytes,
        DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RESPONSE_BYTES
    );
    assert_eq!(
        options.max_requests,
        DEFAULT_UGC_COLLECTION_RESOLVE_MAX_REQUESTS
    );
    assert_eq!(
        options.max_raw_archives,
        DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RAW_ARCHIVES
    );
    assert_eq!(
        options.max_expanded_pages,
        DEFAULT_UGC_COLLECTION_RESOLVE_MAX_EXPANDED_PAGES
    );
    assert_eq!(
        options.max_result_bytes,
        DEFAULT_UGC_COLLECTION_RESOLVE_MAX_RESULT_BYTES
    );
    assert!(options.max_response_bytes <= MAX_UGC_COLLECTION_RESOLVE_RESPONSE_BYTES);
    assert!(options.max_requests <= MAX_UGC_COLLECTION_RESOLVE_REQUESTS);
    assert!(options.max_raw_archives <= MAX_UGC_COLLECTION_RESOLVE_RAW_ARCHIVES);
    assert!(options.max_expanded_pages <= MAX_UGC_COLLECTION_RESOLVE_EXPANDED_PAGES);
    assert!(options.max_result_bytes <= MAX_UGC_COLLECTION_RESOLVE_RESULT_BYTES);
}

#[test]
fn season_episode_group_types_are_reexported() {
    let group = SeasonEpisodeGroup {
        kind: SeasonEpisodeGroupKind::Main,
        source_id: None,
        title: None,
        episode_positions: vec![0, 1],
    };
    assert_eq!(group.episode_positions, vec![0, 1]);
}

#[test]
fn pgc_timetable_types_are_reexported() -> anyhow::Result<()> {
    let episode = PgcTimetableEpisode {
        episode_id: None,
        season_id: 456,
        title: "Example episode".to_owned(),
        pub_index: "第1话".to_owned(),
        pub_time: "20:00".to_owned(),
        pub_ts: 1_792_430_400,
        published: false,
        delayed: true,
        delay_index: Some("延期".to_owned()),
        delay_reason: Some("schedule change".to_owned()),
        cover_url: Some("https://example.test/episode.jpg".to_owned()),
    };
    let timetable = PgcTimetable {
        kind: PgcTimetableKind::Anime,
        latest: vec![episode.clone()],
        days: vec![PgcTimetableDay {
            date: "10-20".to_owned(),
            date_ts: 1_792_454_400,
            day_of_week: 2,
            is_today: true,
            episodes: vec![episode],
        }],
    };
    let serialized = serde_json::to_value(timetable)?;
    assert_eq!(serialized["kind"], "anime");
    assert!(serialized["latest"][0]["episode_id"].is_null());
    assert_eq!(serialized["days"][0]["episodes"][0]["season_id"], 456);
    assert_eq!(serialized["days"][0]["episodes"][0]["published"], false);
    Ok(())
}

#[test]
fn pgc_index_query_types_are_reexported() {
    let query = PgcIndexQuery::new(PgcIndexKind::Movie)
        .with_order(PgcIndexOrder::ReleaseDate)
        .with_sort(PgcIndexSort::Ascending)
        .with_page(2)
        .with_page_size(5)
        .with_filters(PgcIndexFilterSelection {
            area: Some("1".to_owned()),
            ..PgcIndexFilterSelection::default()
        });
    assert_eq!(query.page, 2);
    assert_eq!(query.page_size, 5);
    assert_eq!(query.filters.area.as_deref(), Some("1"));
}

#[test]
fn popular_video_types_are_reexported() {
    let query = PopularVideoQuery::default().with_page(2).with_page_size(5);
    assert_eq!(query.page, 2);
    assert_eq!(query.page_size, 5);
    assert_eq!(POPULAR_VIDEO_MAX_PAGE_SIZE, 20);

    let stats = PopularVideoStats {
        view: Some(10),
        ..PopularVideoStats::default()
    };
    assert_eq!(stats.view, Some(10));
    assert_eq!(stats.like, None);
}

#[test]
fn ranking_video_types_and_options_are_reexported() {
    let client = BiliClient::new(ClientConfig::default());
    assert_eq!(DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES, 1024 * 1024);
    assert_eq!(
        RankingVideoOptions::default().max_response_bytes,
        DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES
    );
    let _configured_call = client.ranking_videos_with_options(RankingVideoOptions {
        max_response_bytes: DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES * 2,
    });
    let page = bbdown_core::RankingVideoPage {
        note: None,
        items: vec![bbdown_core::RankingVideoItem {
            rank: 1,
            aid: 42,
            bvid: None,
            title: "Example".to_owned(),
            author: None,
            author_mid: None,
            duration_seconds: None,
            pub_time: None,
            cover_url: None,
            description: None,
            category_name: None,
            stats: Some(bbdown_core::RankingVideoStats {
                view: Some(7),
                ..bbdown_core::RankingVideoStats::default()
            }),
        }],
    };
    assert_eq!(page.items[0].rank, 1);
    assert_eq!(
        page.items[0].stats.as_ref().and_then(|stats| stats.view),
        Some(7)
    );
}

#[test]
fn category_video_types_are_reexported() {
    let client = BiliClient::new(ClientConfig::default());
    let query = CategoryVideoQuery::new(17)
        .with_batch_size(8)
        .with_max_response_bytes(4096);
    assert_eq!(query.rid, 17);
    assert_eq!(query.batch_size, 8);
    assert_eq!(query.max_response_bytes, 4096);
    assert_eq!(DEFAULT_CATEGORY_VIDEO_BATCH_SIZE, 20);
    assert_eq!(DEFAULT_CATEGORY_VIDEO_MAX_RESPONSE_BYTES, 1024 * 1024);
    let _configured_call = client.category_videos(query);

    let stats = CategoryVideoStats {
        view: Some(12),
        ..CategoryVideoStats::default()
    };
    assert_eq!(stats.view, Some(12));
    assert_eq!(stats.like, None);
    let batch = bbdown_core::CategoryVideoBatch {
        requested_rid: 17,
        requested_batch_size: 8,
        items: vec![],
    };
    assert_eq!(batch.requested_rid, 17);
    assert_eq!(batch.items, Vec::new());
}

#[test]
fn channel_menu_types_are_public_and_serde_round_trip() -> anyhow::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let options = ChannelMenuOptions::new().with_max_response_bytes(4096);
    assert_eq!(options.max_response_bytes, 4096);
    assert_eq!(DEFAULT_CHANNEL_MENU_MAX_RESPONSE_BYTES, 1024 * 1024);
    let _configured_call = client.channel_menu(&options);

    let menu = ChannelMenu {
        scope: "remote_channel_menu_config".to_owned(),
        version_id: Some("opaque-version".to_owned()),
        app_version_id: None,
        entries: vec![ChannelMenuEntry {
            key: Some("root-key".to_owned()),
            name: "Example root".to_owned(),
            url: String::new(),
            route: "route-key".to_owned(),
            channel_id: Some(8),
            sub_channel_id: None,
            tid: Some(0),
            season_type: None,
            enable_sub: Some(0),
            children: vec![ChannelMenuEntry {
                key: None,
                name: "Example child".to_owned(),
                url: "https://www.bilibili.com/c/example/".to_owned(),
                route: "child-route".to_owned(),
                channel_id: None,
                sub_channel_id: Some(17),
                tid: Some(17),
                season_type: None,
                enable_sub: None,
                children: Vec::new(),
            }],
        }],
    };
    let serialized = serde_json::to_value(&menu)?;
    assert_eq!(serialized["scope"], "remote_channel_menu_config");
    assert_eq!(serialized["entries"][0]["tid"], 0);
    assert_eq!(
        serialized["entries"][0]["children"][0]["key"],
        serde_json::Value::Null
    );
    assert_eq!(serde_json::from_value::<ChannelMenu>(serialized)?, menu);
    Ok(())
}

#[test]
fn category_catalog_is_public_and_serde_round_trips() -> anyhow::Result<()> {
    let catalog = category_catalog()?;
    assert_eq!(catalog.entries.len(), 28);
    assert_eq!(
        catalog
            .entries
            .iter()
            .map(|entry| entry.children.len())
            .sum::<usize>(),
        114
    );
    assert_eq!(catalog.scope, "bundled_channel_menu_fallback");

    let serialized = serde_json::to_value(&catalog)?;
    let restored: CategoryCatalog = serde_json::from_value(serialized)?;
    assert_eq!(restored, catalog);

    let entry = CategoryCatalogEntry {
        name: "Example menu entry".to_owned(),
        url: "https://www.bilibili.com/v/douga/".to_owned(),
        channel_id: Some(8),
        sub_channel_id: None,
        tid: Some(1),
        children: Vec::new(),
    };
    assert_eq!(entry.channel_id, Some(8));
    assert_eq!(entry.sub_channel_id, None);
    Ok(())
}

#[test]
fn pgc_index_and_pgc_search_types_are_reexported() -> anyhow::Result<()> {
    let client = BiliClient::new(ClientConfig::default());
    let filters = PgcIndexFilterSelection::default()
        .with_field("year", "[2026,2027)")?
        .with_field("style_id", "10010")?;
    let index_query = PgcIndexQuery::new(PgcIndexKind::Anime)
        .with_order(PgcIndexOrder::StartDate)
        .with_sort(PgcIndexSort::Descending)
        .with_filters(filters);
    assert_eq!(index_query.kind.season_type(), 1);
    assert!(PgcIndexKind::Documentary.supports_filter_field("producer_id"));
    assert_eq!(
        PgcIndexOrder::parse_api_field("5"),
        Some(PgcIndexOrder::StartDate)
    );
    let _index_call = client.pgc_index(index_query);
    let _doc_conditions_call = client.pgc_index_conditions(PgcIndexKind::Documentary);

    let search_query =
        bbdown_core::PgcSearchQuery::new(bbdown_core::PgcSearchKind::FilmAndTv, "流浪地球")
            .with_page(2);
    assert_eq!(search_query.kind.api_value(), "media_ft");
    assert_eq!(bbdown_core::PGC_SEARCH_MAX_ITEMS, 20);
    let _search_call = client.search_pgc(search_query);
    Ok(())
}
