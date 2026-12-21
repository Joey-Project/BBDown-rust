use super::video_search::{
    clean_highlighted_text, get_bounded_json_without_cookie_labeled, normalize_keyword,
};
use super::{
    ApiData, BiliClient, NavData, current_unix_timestamp, wbi_mixin_key, wbi_signed_query,
};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const PGC_SEARCH_MAX_ITEMS: usize = 20;

#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PgcSearchKind {
    Bangumi,
    FilmAndTv,
}

impl PgcSearchKind {
    #[must_use]
    pub const fn api_value(self) -> &'static str {
        match self {
            Self::Bangumi => "media_bangumi",
            Self::FilmAndTv => "media_ft",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PgcSearchQuery {
    pub kind: PgcSearchKind,
    pub keyword: String,
    pub page: u32,
}

impl PgcSearchQuery {
    #[must_use]
    pub fn new(kind: PgcSearchKind, keyword: impl Into<String>) -> Self {
        Self {
            kind,
            keyword: keyword.into(),
            page: 1,
        }
    }

    #[must_use]
    pub fn with_page(mut self, page: u32) -> Self {
        self.page = page;
        self
    }

    pub(crate) fn validate(&self) -> Result<()> {
        let keyword = self.keyword.trim();
        if keyword.is_empty() || keyword.len() > 200 || keyword.chars().any(char::is_control) {
            return Err(Error::InvalidInput(
                "PGC search keyword must contain 1 to 200 non-control bytes".to_owned(),
            ));
        }
        if normalize_keyword(keyword).is_empty() {
            return Err(Error::InvalidInput(
                "PGC search keyword is empty after WBI normalization".to_owned(),
            ));
        }
        if self.page == 0 {
            return Err(Error::InvalidInput(
                "PGC search page must be greater than zero".to_owned(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PgcSearchPage {
    pub kind: PgcSearchKind,
    pub page: u32,
    pub page_size: u32,
    pub total: u64,
    pub total_pages: u32,
    pub next_page: Option<u32>,
    pub items: Vec<PgcSearchItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PgcSearchItem {
    pub season_id: u64,
    pub media_id: Option<u64>,
    pub season_type: Option<u8>,
    pub season_type_name: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub areas: Option<String>,
    pub styles: Option<String>,
    pub index_show: Option<String>,
    pub cover_url: Option<String>,
    pub pub_time: Option<i64>,
    pub episode_count: Option<u32>,
    pub score: Option<String>,
    pub episodes: Vec<PgcSearchEpisode>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PgcSearchEpisode {
    pub episode_id: u64,
    pub title: String,
    pub index_title: Option<String>,
    pub long_title: Option<String>,
    pub cover_url: Option<String>,
    pub release_date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PgcSearchPageData {
    page: Option<u32>,
    #[serde(rename = "numResults")]
    total: Option<u64>,
    #[serde(rename = "numPages")]
    total_pages: Option<u32>,
    pagesize: Option<u32>,
    result: Option<Vec<SearchPgcRow>>,
}

#[derive(Debug, Deserialize)]
struct SearchPgcRow {
    #[serde(rename = "type")]
    item_type: Option<String>,
    media_id: Option<u64>,
    season_id: Option<u64>,
    pgc_season_id: Option<u64>,
    season_type: Option<u8>,
    season_type_name: Option<String>,
    title: Option<String>,
    org_title: Option<String>,
    areas: Option<String>,
    styles: Option<String>,
    index_show: Option<String>,
    cover: Option<String>,
    pubtime: Option<i64>,
    ep_size: Option<u32>,
    media_score: Option<SearchMediaScore>,
    eps: Option<Vec<SearchPgcEpisodeRow>>,
}

#[derive(Debug, Deserialize)]
struct SearchMediaScore {
    score: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct SearchPgcEpisodeRow {
    id: Option<u64>,
    title: Option<String>,
    index_title: Option<String>,
    long_title: Option<String>,
    cover: Option<String>,
    release_date: Option<String>,
}

impl SearchPgcEpisodeRow {
    fn into_episode(self) -> Option<PgcSearchEpisode> {
        let episode_id = self.id.filter(|id| *id > 0)?;
        let title = self
            .title
            .map(|value| clean_highlighted_text(&value))
            .filter(|value| !value.is_empty())?;
        Some(PgcSearchEpisode {
            episode_id,
            title,
            index_title: non_empty_cleaned(self.index_title),
            long_title: non_empty_cleaned(self.long_title),
            cover_url: non_empty_trimmed(self.cover),
            release_date: non_empty_trimmed(self.release_date),
        })
    }
}

impl SearchPgcRow {
    fn into_item(self, kind: PgcSearchKind) -> Option<PgcSearchItem> {
        if self.item_type.as_deref() != Some(kind.api_value()) {
            return None;
        }
        let primary_season = self.season_id.filter(|id| *id > 0);
        let fallback_season = self.pgc_season_id.filter(|id| *id > 0);
        if let (Some(primary), Some(fallback)) = (primary_season, fallback_season)
            && primary != fallback
        {
            return None;
        }
        let season_id = primary_season.or(fallback_season)?;
        let title = self
            .title
            .map(|value| clean_highlighted_text(&value))
            .filter(|value| !value.is_empty())?;
        let score = self
            .media_score
            .and_then(|media_score| media_score.score)
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(format_score);
        let mut seen_episodes = HashSet::new();
        let episodes = self
            .eps
            .unwrap_or_default()
            .into_iter()
            .filter_map(SearchPgcEpisodeRow::into_episode)
            .filter(|episode| seen_episodes.insert(episode.episode_id))
            .collect();
        Some(PgcSearchItem {
            season_id,
            media_id: self.media_id.filter(|id| *id > 0),
            season_type: self.season_type.filter(|value| *value > 0),
            season_type_name: non_empty_trimmed(self.season_type_name),
            title,
            original_title: non_empty_cleaned(self.org_title),
            areas: non_empty_trimmed(self.areas),
            styles: non_empty_trimmed(self.styles),
            index_show: non_empty_trimmed(self.index_show),
            cover_url: non_empty_trimmed(self.cover),
            pub_time: self.pubtime.filter(|value| *value > 0),
            episode_count: self.ep_size.filter(|value| *value > 0),
            score,
            episodes,
        })
    }
}

pub(super) async fn search_pgc(
    client: &BiliClient,
    query: PgcSearchQuery,
) -> Result<PgcSearchPage> {
    query.validate()?;

    let mut bounded_client = client.clone();
    bounded_client.http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(BiliClient::http_error_without_url)?;
    let nav_url =
        BiliClient::endpoint_url(&client.config.endpoints.api_base, "/x/web-interface/nav")?;
    let nav: ApiData<NavData> =
        get_bounded_json_without_cookie_labeled(&bounded_client, nav_url, "PGC search").await?;
    if nav.code != 0 && nav.code != -101 {
        return Err(Error::Api {
            code: nav.code,
            message: nav.message,
        });
    }
    let nav_data = nav.data.ok_or(Error::MissingField("data.wbi_img"))?;
    let mixin_key = wbi_mixin_key(
        nav_data
            .wbi_img
            .img_url
            .as_deref()
            .ok_or(Error::MissingField("data.wbi_img.img_url"))?,
        nav_data
            .wbi_img
            .sub_url
            .as_deref()
            .ok_or(Error::MissingField("data.wbi_img.sub_url"))?,
    )?;
    let signed_query = signed_pgc_search_query(
        query.kind,
        &query.keyword,
        query.page,
        &mixin_key,
        &current_unix_timestamp().to_string(),
    )?;
    let mut url = BiliClient::endpoint_url(
        &client.config.endpoints.api_base,
        "/x/web-interface/wbi/search/type",
    )?;
    url.set_query(Some(&signed_query));
    let response: ApiData<PgcSearchPageData> =
        get_bounded_json_without_cookie_labeled(&bounded_client, url, "PGC search").await?;
    let data = response.into_data()?;
    let total = data.total.ok_or(Error::MissingField("data.numResults"))?;
    let total_pages = data
        .total_pages
        .ok_or(Error::MissingField("data.numPages"))?;
    let page_size = data.pagesize.ok_or(Error::MissingField("data.pagesize"))?;
    let actual_page = data.page.unwrap_or(query.page);
    if actual_page == 0 {
        return Err(Error::InvalidInput(
            "PGC search returned an invalid page number".to_owned(),
        ));
    }
    if page_size == 0 || page_size as usize > PGC_SEARCH_MAX_ITEMS {
        return Err(Error::InvalidInput(format!(
            "PGC search page size must be between 1 and {PGC_SEARCH_MAX_ITEMS}"
        )));
    }
    let rows = data.result.unwrap_or_default();
    if rows.len() > PGC_SEARCH_MAX_ITEMS || rows.len() > page_size as usize {
        return Err(Error::InvalidInput(format!(
            "PGC search returned more than the {PGC_SEARCH_MAX_ITEMS}-item page limit"
        )));
    }
    let mut seen_seasons = HashSet::new();
    let items = rows
        .into_iter()
        .filter_map(|row| row.into_item(query.kind))
        .filter(|item| seen_seasons.insert(item.season_id))
        .collect();
    let next_page = if actual_page < total_pages {
        actual_page.checked_add(1)
    } else {
        None
    };
    Ok(PgcSearchPage {
        kind: query.kind,
        page: actual_page,
        page_size,
        total,
        total_pages,
        next_page,
        items,
    })
}

fn signed_pgc_search_query(
    kind: PgcSearchKind,
    keyword: &str,
    page: u32,
    mixin_key: &str,
    wts: &str,
) -> Result<String> {
    let keyword = normalize_keyword(keyword.trim());
    if keyword.is_empty() {
        return Err(Error::InvalidInput(
            "PGC search keyword is empty after WBI normalization".to_owned(),
        ));
    }
    let params = vec![
        ("keyword", keyword),
        ("page", page.to_string()),
        ("search_type", kind.api_value().to_owned()),
        ("wts", wts.to_owned()),
    ];
    Ok(wbi_signed_query(params, mixin_key))
}

fn non_empty_trimmed(raw: Option<String>) -> Option<String> {
    raw.map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn non_empty_cleaned(raw: Option<String>) -> Option<String> {
    raw.map(|value| clean_highlighted_text(&value))
        .filter(|value| !value.is_empty())
}

fn format_score(score: f64) -> String {
    let formatted = format!("{score:.1}");
    formatted
        .strip_suffix(".0")
        .map_or(formatted.clone(), ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{
        PgcSearchEpisode, PgcSearchItem, PgcSearchKind, PgcSearchQuery, search_pgc,
        signed_pgc_search_query,
    };
    use crate::{BiliClient, ClientConfig, Credentials, EndpointConfig, Error};
    use httpmock::prelude::*;
    use serde_json::{Value, json};

    fn nav_response(code: i64) -> Value {
        json!({"code": code, "message": "nav", "data": {"wbi_img": {
            "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
            "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
        }}})
    }

    fn test_client(server: &MockServer) -> BiliClient {
        BiliClient::new(ClientConfig::new(
            EndpointConfig::default().with_api_base(server.base_url()),
            Credentials::default().with_cookie("tracking=local-only"),
        ))
    }

    fn pgc_row(search_type: &str, season_id: u64, season_type: u8, title: &str) -> Value {
        json!({
            "type": search_type,
            "media_id": 28_223_043,
            "season_id": season_id,
            "pgc_season_id": season_id,
            "season_type": season_type,
            "season_type_name": if season_type == 3 { "纪录片" } else { "番剧" },
            "title": title,
            "org_title": "Original <em>Title</em>",
            "areas": "中国大陆",
            "styles": "美食/人文",
            "index_show": "全7集",
            "cover": "https://example.test/cover.jpg",
            "pubtime": 1_738_512_000,
            "ep_size": 7,
            "media_score": {"score": 9.4, "user_count": 521},
            "eps": [
                {
                    "id": 1_661_407,
                    "title": "1",
                    "index_title": "1",
                    "long_title": "绝活",
                    "cover": "https://example.test/ep1.jpg",
                    "release_date": "2025-02-03"
                },
                {
                    "id": 1_661_407,
                    "title": "duplicate"
                },
                {
                    "id": 0,
                    "title": "invalid"
                }
            ]
        })
    }

    #[test]
    fn query_validation_and_signing_reject_invalid_inputs() -> anyhow::Result<()> {
        for query in [
            PgcSearchQuery::new(PgcSearchKind::Bangumi, " "),
            PgcSearchQuery::new(PgcSearchKind::Bangumi, "!'()*"),
            PgcSearchQuery::new(PgcSearchKind::FilmAndTv, "bad\nquery"),
            PgcSearchQuery::new(PgcSearchKind::FilmAndTv, "valid").with_page(0),
        ] {
            assert!(matches!(query.validate(), Err(Error::InvalidInput(_))));
        }

        let signed = signed_pgc_search_query(
            PgcSearchKind::FilmAndTv,
            " ! 流浪地球 * ",
            2,
            "0123456789abcdef",
            "1700000000",
        )?;
        assert!(signed.contains("search_type=media_ft"));
        assert!(signed.contains("page=2"));
        assert!(signed.contains("w_rid="));
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)]
    async fn search_pgc_parses_typed_bangumi_and_film_and_tv_without_cookies() -> anyhow::Result<()>
    {
        let server = MockServer::start();
        let nav = server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/nav")
                .header_missing("Cookie");
            then.status(200).json_body(nav_response(-101));
        });
        let bangumi = server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("search_type", "media_bangumi")
                .query_param("keyword", "凡人修仙传")
                .query_param("page", "1")
                .query_param_exists("wts")
                .query_param_exists("w_rid")
                .header_missing("Cookie");
            then.status(200).json_body(json!({
                "code": 0,
                "data": {
                    "page": 1,
                    "numResults": 21,
                    "numPages": 2,
                    "pagesize": 20,
                    "result": [
                        pgc_row("media_bangumi", 28_747, 4, "<em class=\"keyword\">凡人修仙传</em>"),
                        pgc_row("media_bangumi", 28_747, 4, "duplicate"),
                        {"type": "video", "aid": 1, "bvid": "BV1Q541167Qg", "title": "ordinary video"},
                        {"type": "media_ft", "season_id": 99_999, "title": "wrong search type"},
                        {"type": "media_bangumi", "season_id": 10, "pgc_season_id": 11, "title": "conflicting season ids"}
                    ]
                }
            }));
        });
        let film = server.mock(|when, then| {
            when.method(GET)
                .path("/x/web-interface/wbi/search/type")
                .query_param("search_type", "media_ft")
                .query_param("keyword", "舌尖上的中国")
                .query_param("page", "1")
                .header_missing("Cookie");
            then.status(200).json_body(json!({
                "code": 0,
                "data": {
                    "page": 1,
                    "numResults": 1,
                    "numPages": 1,
                    "pagesize": 20,
                    "result": [
                        pgc_row("media_ft", 95_645, 3, "<em>舌尖上的中国</em>4")
                    ]
                }
            }));
        });

        let client = test_client(&server);
        let bangumi_page = search_pgc(
            &client,
            PgcSearchQuery::new(PgcSearchKind::Bangumi, "凡人修仙传"),
        )
        .await?;
        assert_eq!(bangumi_page.kind, PgcSearchKind::Bangumi);
        assert_eq!(bangumi_page.page, 1);
        assert_eq!(bangumi_page.next_page, Some(2));
        assert_eq!(bangumi_page.items.len(), 1);
        assert_eq!(
            bangumi_page.items[0],
            PgcSearchItem {
                season_id: 28_747,
                media_id: Some(28_223_043),
                season_type: Some(4),
                season_type_name: Some("番剧".to_owned()),
                title: "凡人修仙传".to_owned(),
                original_title: Some("Original Title".to_owned()),
                areas: Some("中国大陆".to_owned()),
                styles: Some("美食/人文".to_owned()),
                index_show: Some("全7集".to_owned()),
                cover_url: Some("https://example.test/cover.jpg".to_owned()),
                pub_time: Some(1_738_512_000),
                episode_count: Some(7),
                score: Some("9.4".to_owned()),
                episodes: vec![PgcSearchEpisode {
                    episode_id: 1_661_407,
                    title: "1".to_owned(),
                    index_title: Some("1".to_owned()),
                    long_title: Some("绝活".to_owned()),
                    cover_url: Some("https://example.test/ep1.jpg".to_owned()),
                    release_date: Some("2025-02-03".to_owned()),
                }],
            }
        );

        let film_page = search_pgc(
            &client,
            PgcSearchQuery::new(PgcSearchKind::FilmAndTv, "舌尖上的中国"),
        )
        .await?;
        assert_eq!(film_page.kind, PgcSearchKind::FilmAndTv);
        assert_eq!(film_page.next_page, None);
        assert_eq!(film_page.items.len(), 1);
        assert_eq!(film_page.items[0].season_id, 95_645);
        assert_eq!(film_page.items[0].season_type, Some(3));
        assert_eq!(
            film_page.items[0].season_type_name.as_deref(),
            Some("纪录片")
        );
        assert_eq!(film_page.items[0].title, "舌尖上的中国4");

        assert_eq!(nav.calls(), 2);
        assert_eq!(bangumi.calls(), 1);
        assert_eq!(film.calls(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn search_pgc_handles_empty_results_and_rejects_oversized_or_redirected_responses()
    -> anyhow::Result<()> {
        let server = MockServer::start();
        let _nav = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/nav");
            then.status(200).json_body(nav_response(0));
        });
        let mut empty = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/wbi/search/type");
            then.status(200).json_body(json!({
                "code": 0,
                "data": {"page": 1, "numResults": 0, "numPages": 0, "pagesize": 20}
            }));
        });
        let client = test_client(&server);
        let page = search_pgc(
            &client,
            PgcSearchQuery::new(PgcSearchKind::Bangumi, "无结果"),
        )
        .await?;
        assert_eq!(page.items, Vec::new());
        assert_eq!(page.total, 0);
        assert_eq!(page.next_page, None);
        empty.delete();

        let redirect = server.mock(|when, then| {
            when.method(GET).path("/x/web-interface/wbi/search/type");
            then.status(302).header("location", "/elsewhere");
        });
        assert!(matches!(
            search_pgc(&client, PgcSearchQuery::new(PgcSearchKind::FilmAndTv, "redirect")).await,
            Err(Error::InvalidInput(message)) if message.contains("redirected")
        ));
        redirect.assert_calls(1);
        Ok(())
    }
}
