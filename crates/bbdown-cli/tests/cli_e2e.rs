use anyhow::Context;
use assert_cmd::Command;
use bbdown_core::{
    AccessKeyProvider, AccessKeyProviderSecret, AccessKeyRefreshKeypair, AccessKeyRefreshProvider,
    CredentialKind, CredentialLifecycleMetadata, CredentialLifecycleSource,
    CredentialProfileMetadata, CredentialProfileSecrets, CredentialProfiles,
    CredentialRefreshSecret, CredentialStore, Credentials,
    DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES, VIDEO_SEARCH_MAX_ITEMS,
};
use httpmock::MockServer;
use httpmock::prelude::*;
use prost::Message as _;
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
#[cfg(unix)]
use std::process::{Command as StdCommand, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

const CLI_OVERRIDE_ENV_VARS: &[&str] = &[
    "BBDOWN_API_BASE",
    "BBDOWN_PGC_BASE",
    "BBDOWN_WEB_BASE",
    "BBDOWN_INTL_BASE",
    "BBDOWN_INTL_PASSPORT_BASE",
    "BBDOWN_COMMENT_BASE",
    "BBDOWN_PASSPORT_BASE",
    "BBDOWN_TV_API_BASE",
    "BBDOWN_APP_GRPC_BASE",
    "BBDOWN_APP_PGC_GRPC_BASE",
    "BBDOWN_TV_PASSPORT_BASE",
    "BBDOWN_TV_PASSPORT_POLL_BASE",
    "BBDOWN_PLAYURL_MODE",
    "BBDOWN_RESTRICTED_AREA",
    "BBDOWN_RESTRICTED_AREA_PROXY",
    "BBDOWN_RESTRICTED_API_PROXY",
    "BBDOWN_CREDENTIAL_FILE",
    "BBDOWN_CREDENTIAL_PROFILE",
    "BBDOWN_CREDENTIAL_PREFLIGHT",
    "BBDOWN_CREDENTIAL_STALE_AFTER_SECONDS",
    "BBDOWN_CREDENTIAL_EXPIRING_WITHIN_SECONDS",
    "BBDOWN_REQUEST_TIMEOUT_SECONDS",
    "BBDOWN_COOKIE",
    "BBDOWN_ACCESS_KEY",
];

// Synthetic token fixture IDs from the reviewed catalog: access-expired, access-a, refresh-a, refresh-b.
const SEARCH_PGC_EXPIRED_ACCESS_KEY: &str = "codex_synth_v1_access_expired";
const SEARCH_PGC_RENEWED_ACCESS_KEY: &str = "codex_synth_v1_access_a";
const SEARCH_PGC_OLD_REFRESH_TOKEN: &str = "codex_synth_v1_refresh_a";
const SEARCH_PGC_NEW_REFRESH_TOKEN: &str = "codex_synth_v1_refresh_b";
const PGC_SERVICE_COOKIE_FIXTURE: &str = "codex_synth_v1_bearer_a";

#[test]
fn cli_version_reports_package_version() -> anyhow::Result<()> {
    let mut command = bbdown_command()?;
    let output = command
        .arg("--version")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(
        String::from_utf8(output)?,
        format!("bbdown {}\n", env!("CARGO_PKG_VERSION"))
    );
    Ok(())
}

#[test]
fn pgc_metadata_service_cli_routes_info_without_credentials_or_official_fallback()
-> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let season = service.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Service Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "title": "1"}
                ]
            }
        }));
    });
    let official_season = official.mock(|when, then| {
        when.method(GET).path("/pgc/view/web/season");
        then.status(500);
    });

    let output = bbdown_command()?
        .args([
            "--pgc-base",
            official.base_url().as_str(),
            "--pgc-metadata-service-base",
            service.base_url().as_str(),
            "--pgc-metadata-service-capabilities",
            "season",
            "--credential-file",
            credential_file
                .to_str()
                .context("credential path is UTF-8")?,
            "info",
            "ep1000",
            "--json",
        ])
        .env("BBDOWN_COOKIE", PGC_SERVICE_COOKIE_FIXTURE)
        .env("BBDOWN_ACCESS_KEY", SEARCH_PGC_RENEWED_ACCESS_KEY)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output: Value = serde_json::from_slice(&output)?;
    assert!(output.to_string().contains("Service Season"));
    season.assert();
    official_season.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_metadata_service_cli_requires_base_and_capabilities_together() -> anyhow::Result<()> {
    let missing_capabilities = bbdown_command()?
        .args([
            "--pgc-metadata-service-base",
            "http://127.0.0.1:1",
            "info",
            "ep1000",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8(missing_capabilities)?.contains("pgc-metadata-service-capabilities"));

    let missing_base = bbdown_command()?
        .args([
            "--pgc-metadata-service-capabilities",
            "season",
            "info",
            "ep1000",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8(missing_base)?.contains("pgc-metadata-service-base"));
    Ok(())
}

#[test]
fn search_json_uses_configured_api_base_and_only_requests_metadata() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    let search = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "猫咪视频")
            .query_param("page", "2")
            .query_param("order", "click")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "page": 2,
                "pages": 3,
                "numResults": 41,
                "numPages": 3,
                "pagesize": 1,
                "result": [{
                    "type": "video",
                    "id": 170_001,
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "title": "猫咪的日常",
                    "author": "视频作者",
                    "mid": 123,
                    "duration": "01:02",
                    "pubdate": 1_700_000_000,
                    "play": 456,
                    "review": 7,
                    "video_review": 8,
                    "favorites": 9
                }]
            }
        }));
    });
    let view = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/view");
        then.status(500);
    });
    let playurl = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(500);
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("猫咪视频")
        .arg("--page")
        .arg("2")
        .arg("--order")
        .arg("click")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["page"], 2);
    assert_eq!(json["page_size"], 1);
    assert_eq!(json["total"], 41);
    assert_eq!(json["total_pages"], 3);
    assert_eq!(json["next_page"], 3);
    assert_eq!(json["items"][0]["bvid"], "BV1Q541167Qg");
    assert_eq!(json["items"][0]["title"], "猫咪的日常");
    assert_eq!(json["items"][0]["author"], "视频作者");
    search.assert();
    view.assert_calls(0);
    playurl.assert_calls(0);
    Ok(())
}

#[test]
fn category_json_requests_one_source_batch_and_skips_credential_setup() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let category = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/newlist")
            .query_param("rid", "84")
            .query_param("pn", "1")
            .query_param("ps", "2")
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "archives": [{
                    "aid": 501,
                    "title": "Category metadata",
                    "tid": 17,
                    "tname": "Source category",
                    "tidv2": 1701,
                    "tnamev2": "Source category v2",
                    "owner": {"mid": 8, "name": "Author"},
                    "stat": {"view": 99}
                }, {
                    "aid": 502,
                    "title": "Optional fields absent"
                }]
            }
        }));
    });
    let detail = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/view");
        then.status(500);
    });
    let media = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(500);
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--resolver")
        .arg("unknown-resolver")
        .arg("--restricted-area-proxy")
        .arg("not a valid proxy")
        .arg("--api-base")
        .arg(server.base_url())
        .args([
            "category",
            "list",
            "--rid",
            "84",
            "--batch-size",
            "2",
            "--max-response-bytes",
            "4096",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["requested_rid"], 84);
    assert_eq!(json["requested_batch_size"], 2);
    assert_eq!(json["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(json["items"][0]["category_id"], 17);
    assert_eq!(json["items"][0]["category_name"], "Source category");
    assert_eq!(json["items"][0]["category_v2_id"], 1701);
    assert_eq!(json["items"][0]["category_v2_name"], "Source category v2");
    assert_eq!(json["items"][0]["stats"]["view"], 99);
    assert!(json["items"][1]["category_id"].is_null());
    assert!(json["items"][1]["author"].is_null());
    assert!(!credential_file.exists());
    category.assert_calls(1);
    detail.assert_calls(0);
    media.assert_calls(0);
    Ok(())
}

#[test]
fn category_human_output_shows_requested_batch_and_optional_row_metadata() -> anyhow::Result<()> {
    let server = MockServer::start();
    let category = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/newlist")
            .query_param("rid", "84")
            .query_param("pn", "1")
            .query_param("ps", "20")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "archives": [{
                    "aid": 501,
                    "title": "Category metadata",
                    "tname": "Independent row category",
                    "tnamev2": "Optional second category"
                }]
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["category", "list", "--rid", "84"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output)?;
    assert!(output.contains("requested rid: 84"));
    assert!(output.contains("requested batch size: 20"));
    assert!(output.contains("items: 1"));
    assert!(output.contains("title=Category metadata"));
    assert!(output.contains("category: Independent row category"));
    assert!(output.contains("category v2: Optional second category"));
    category.assert_calls(1);
    Ok(())
}

#[test]
fn category_rejects_invalid_options_and_does_not_accept_pagination() -> anyhow::Result<()> {
    let server = MockServer::start();
    let category = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/newlist");
        then.status(500);
    });
    for args in [
        vec!["category", "list", "--rid", "0"],
        vec!["category", "list", "--rid", "84", "--batch-size", "0"],
        vec![
            "category",
            "list",
            "--rid",
            "84",
            "--max-response-bytes",
            "0",
        ],
        vec!["category", "list", "--rid", "84", "--page", "2"],
    ] {
        bbdown_command()?
            .arg("--api-base")
            .arg(server.base_url())
            .args(args)
            .assert()
            .failure();
    }
    category.assert_calls(0);
    Ok(())
}

#[test]
fn category_response_byte_limit_is_enforced() -> anyhow::Result<()> {
    let server = MockServer::start();
    let category = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/newlist")
            .query_param("rid", "84")
            .query_param("pn", "1")
            .query_param("ps", "20");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "archives": [{"aid": 501, "title": "x".repeat(256)}]
            }
        }));
    });

    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args([
            "category",
            "list",
            "--rid",
            "84",
            "--max-response-bytes",
            "64",
        ])
        .assert()
        .failure();
    category.assert_calls(1);
    Ok(())
}

#[test]
fn category_catalog_json_is_bundled_offline_and_preserves_source_rows() -> anyhow::Result<()> {
    let server = MockServer::start();
    let unexpected = mock_unexpected_request(&server);
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("absent-credentials.json");
    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg("not a valid endpoint")
        .arg("--resolver")
        .arg("unknown-resolver")
        .arg("--restricted-area-proxy")
        .arg("not a valid proxy")
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--request-timeout-seconds")
        .arg("0")
        .args(["category", "catalog", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let catalog: Value = serde_json::from_slice(&output)?;
    assert_eq!(catalog["scope"], "bundled_channel_menu_fallback");
    assert_ne!(catalog["captured_at"].as_str().unwrap_or_default(), "");
    assert_ne!(catalog["source_url"].as_str().unwrap_or_default(), "");
    assert_ne!(catalog["source_asset_url"].as_str().unwrap_or_default(), "");
    let source_hash = catalog["source_asset_sha256"].as_str().unwrap_or_default();
    assert_eq!(source_hash.len(), 64);
    assert!(
        source_hash
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    let entries = catalog["entries"]
        .as_array()
        .context("category catalog entries should be an array")?;
    assert_eq!(entries.len(), 28);
    assert!(entries[0]["name"].as_str().is_some());
    assert!(entries[0]["url"].as_str().is_some());
    assert!(entries[0].get("channel_id").is_some());
    assert!(entries[0].get("sub_channel_id").is_some());
    assert!(entries[0].get("tid").is_some());
    assert!(entries[0]["children"].as_array().is_some());
    let first_child = &entries[0]["children"][0];
    assert!(first_child["name"].as_str().is_some());
    assert!(first_child["url"].as_str().is_some());
    assert!(first_child.get("channel_id").is_some());
    assert!(first_child.get("sub_channel_id").is_some());
    assert!(first_child.get("tid").is_some());
    assert!(first_child["children"].as_array().is_some());
    assert_eq!(count_category_catalog_entries(&catalog["entries"]), 142);
    assert_eq!(count_missing_category_tids(&catalog["entries"]), 12);
    let mut tids = Vec::new();
    collect_category_catalog_tids(entries, &mut tids);
    for repeated_tid in [17, 138, 246] {
        assert!(tids.iter().filter(|tid| **tid == repeated_tid).count() > 1);
    }
    assert!(!credential_file.exists());
    unexpected.assert_calls(0);

    bbdown_command()?
        .args([
            "--api-base",
            "not a valid API base",
            "--request-timeout-seconds",
            "0",
            "category",
            "catalog",
            "--json",
        ])
        .assert()
        .success();
    Ok(())
}

#[test]
fn category_catalog_human_output_preserves_hierarchy_and_explains_identifiers() -> anyhow::Result<()>
{
    let catalog = bbdown_core::category_catalog()?;
    let parent = catalog
        .entries
        .iter()
        .find(|entry| !entry.children.is_empty())
        .context("bundled category menu should contain a nested entry")?;
    let child = &parent.children[0];
    let output = bbdown_command()?
        .args([
            "--api-base",
            "not a valid API base",
            "--request-timeout-seconds",
            "0",
            "category",
            "catalog",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output)?;
    assert!(output.contains("Dated bundled menu snapshot (source fallback)"));
    assert!(output.contains(&format!("captured at: {}", catalog.captured_at)));
    assert!(output.contains(&format!("scope: {}", catalog.scope)));
    assert!(output.contains(&format!("source: {}", catalog.source_url)));
    assert!(output.contains(&format!("source asset: {}", catalog.source_asset_url)));
    assert!(output.contains(&format!(
        "source asset SHA-256: {}",
        catalog.source_asset_sha256
    )));
    assert!(output.contains(&category_catalog_entry_line(parent, 0)));
    assert!(output.contains(&category_catalog_entry_line(child, 1)));
    assert!(output.contains("menu TIDs are source identifiers"));
    assert!(output.contains("no mapping to video-list RIDs is applied"));
    Ok(())
}

#[test]
fn category_catalog_help_describes_discovery_and_first_batch_command() -> anyhow::Result<()> {
    let help = bbdown_command()?
        .args(["category", "catalog", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(help)?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(help.contains("verified video-list RID"));
    assert!(help.contains("category list --rid"));
    assert!(help.contains("--json"));
    bbdown_command()?
        .args(["category", "catalog", "--page", "2"])
        .assert()
        .failure();
    Ok(())
}

#[test]
fn category_catalog_live_uses_anonymous_api_and_preserves_configured_children() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("absent-credentials.json");
    let raw_menu_record = serde_json::json!({
        "name": "Root channel",
        "url": "https://www.bilibili.com/v/channel/root",
        "route": "/v/channel/root",
        "channelId": 0,
        "subChannelId": 0,
        "tid": 0,
        "seasonType": 0,
        "config": {"enableSub": 0},
        "sub": [{
            "name": "Configured child",
            "url": "",
            "route": "/v/channel/root/child",
            "channelId": 0,
            "subChannelId": 0,
            "tid": 0,
            "seasonType": 0,
            "config": {"enableSub": 1},
            "sub": []
        }]
    });
    let root_record = serde_json::to_string(&raw_menu_record)?;
    let data = serde_json::json!({
        "channel_list.sort": "[\"root-key\"]",
        "channel_list.root-key": root_record,
        "side_channel_list.sort": "[]"
    });
    let response = serde_json::json!({
        "code": 0,
        "data": {
            "versionId": "opaque-menu-version",
            "appVersionId": "opaque-app-version",
            "data": data
        }
    });
    let menu = server.mock(|when, then| {
        when.method(GET)
            .path("/x/kv-frontend/namespace/data")
            .query_param("appKey", "333.1339")
            .query_param("nscode", "10")
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&response);
    });

    let output = bbdown_command()?
        .args([
            "--api-base",
            server.base_url().as_str(),
            "--pgc-base",
            "not a valid endpoint",
            "--resolver",
            "unknown-resolver",
            "--restricted-area-proxy",
            "not a valid proxy",
            "--credential-file",
            credential_file
                .to_str()
                .context("credential path is UTF-8")?,
            "--credential-profile",
            "missing-profile",
            "--credential-preflight",
            "renew",
            "--request-timeout-seconds",
            "5",
            "category",
            "catalog",
            "--live",
            "--max-response-bytes",
            "4096",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["scope"], "remote_channel_menu_config");
    assert_eq!(json["version_id"], "opaque-menu-version");
    assert_eq!(json["app_version_id"], "opaque-app-version");
    assert_eq!(json["entries"][0]["key"], "root-key");
    assert_eq!(json["entries"][0]["channel_id"], 0);
    assert_eq!(json["entries"][0]["enable_sub"], 0);
    assert_eq!(
        json["entries"][0]["children"][0]["name"],
        "Configured child"
    );
    assert_eq!(json["entries"][0]["children"][0]["url"], "");
    assert_eq!(json["entries"][0]["children"][0]["tid"], 0);
    assert!(!credential_file.exists());
    menu.assert_calls(1);

    assert_human_channel_menu_output(&server)?;
    menu.assert_calls(2);
    Ok(())
}

fn assert_human_channel_menu_output(server: &MockServer) -> anyhow::Result<()> {
    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["category", "catalog", "--live"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output)?;
    assert!(output.contains("Remote channel-menu configuration"));
    assert!(output.contains("scope: remote_channel_menu_config"));
    assert!(output.contains("version: opaque-menu-version"));
    assert!(output.contains("app version: opaque-app-version"));
    assert!(output.contains("entries: 1 top-level, 1 nested"));
    assert!(output.contains("configured children are retained when enable_sub=0"));
    assert!(output.contains("channel identifiers are not mapped to video-list RIDs"));
    assert!(output.contains("Root channel | key=root-key channel_id=0"));
    assert!(output.contains("Configured child | key=- channel_id=0"));
    assert!(output.contains("url=-"));
    Ok(())
}

#[test]
fn category_catalog_live_requires_positive_limits_and_never_falls_back_offline()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let failed_menu = server.mock(|when, then| {
        when.method(GET).path("/x/kv-frontend/namespace/data");
        then.status(503).body("live menu unavailable");
    });
    for args in [
        vec!["category", "catalog", "--max-response-bytes", "4096"],
        vec!["category", "catalog", "--live", "--max-response-bytes", "0"],
    ] {
        bbdown_command()?
            .arg("--api-base")
            .arg(server.base_url())
            .args(args)
            .assert()
            .failure();
    }
    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args([
            "--request-timeout-seconds",
            "0",
            "category",
            "catalog",
            "--live",
        ])
        .assert()
        .failure();
    failed_menu.assert_calls(0);

    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["category", "catalog", "--live", "--json"])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(output)?;
    assert!(stderr.contains("live menu unavailable") || stderr.contains("503"));
    failed_menu.assert_calls(1);
    Ok(())
}

#[test]
fn category_catalog_live_does_not_follow_redirects() -> anyhow::Result<()> {
    let source = MockServer::start();
    let destination = MockServer::start();
    let unexpected = mock_unexpected_request(&destination);
    let redirect = source.mock(|when, then| {
        when.method(GET).path("/x/kv-frontend/namespace/data");
        then.status(302)
            .header("Location", format!("{}/menu", destination.base_url()));
    });

    bbdown_command()?
        .arg("--api-base")
        .arg(source.base_url())
        .args(["category", "catalog", "--live"])
        .assert()
        .failure();
    redirect.assert_calls(1);
    unexpected.assert_calls(0);
    Ok(())
}

fn count_category_catalog_entries(entries: &Value) -> usize {
    entries.as_array().map_or(0, |items| {
        items
            .iter()
            .map(|item| 1 + count_category_catalog_entries(&item["children"]))
            .sum()
    })
}

fn count_missing_category_tids(entries: &Value) -> usize {
    entries.as_array().map_or(0, |items| {
        items
            .iter()
            .map(|item| {
                let current = usize::from(item["tid"].is_null());
                current + count_missing_category_tids(&item["children"])
            })
            .sum()
    })
}

fn collect_category_catalog_tids(entries: &[Value], tids: &mut Vec<u64>) {
    for entry in entries {
        if let Some(tid) = entry["tid"].as_u64() {
            tids.push(tid);
        }
        if let Some(children) = entry["children"].as_array() {
            collect_category_catalog_tids(children, tids);
        }
    }
}

fn category_catalog_entry_line(entry: &bbdown_core::CategoryCatalogEntry, depth: usize) -> String {
    let channel_id = entry
        .channel_id
        .map_or_else(|| "-".to_owned(), |value| value.to_string());
    let sub_channel_id = entry
        .sub_channel_id
        .map_or_else(|| "-".to_owned(), |value| value.to_string());
    let tid = entry
        .tid
        .map_or_else(|| "-".to_owned(), |value| value.to_string());
    format!(
        "{}- {} | channel_id={channel_id} sub_channel_id={sub_channel_id} tid={tid} | {}",
        "  ".repeat(depth),
        entry.name,
        entry.url
    )
}

#[test]
fn popular_json_keeps_source_order_and_only_hydrates_an_explicit_bvid_plan() -> anyhow::Result<()> {
    let server = MockServer::start();
    let popular = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/popular")
            .query_param("pn", "2")
            .query_param("ps", "2")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "no_more": false,
                "list": [
                    {
                        "aid": 455_017_605,
                        "bvid": "BV1Q541167Qg",
                        "title": "First source row",
                        "owner": {"mid": 42, "name": "First author"},
                        "duration": 73,
                        "stat": {"view": 1234, "like": 56}
                    },
                    {
                        "aid": 170_001,
                        "title": "Second source row",
                        "owner": {"name": "Second author"}
                    }
                ]
            }
        }));
    });
    let view = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 455_017_605,
                "bvid": "BV1Q541167Qg",
                "title": "Planned video",
                "owner": {"mid": 1, "name": "Planner"},
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    let playurl = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -404,
            "message": "must not be requested while listing"
        }));
    });

    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .arg("popular")
        .arg("--page")
        .arg("2")
        .arg("--page-size")
        .arg("2")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["requested_page"], 2);
    assert_eq!(json["requested_page_size"], 2);
    assert_eq!(json["has_next"], true);
    assert_eq!(json["next_page"], 3);
    assert_eq!(json["items"][0]["title"], "First source row");
    assert_eq!(json["items"][0]["author"], "First author");
    assert_eq!(json["items"][0]["stats"]["view"], 1234);
    assert_eq!(json["items"][1]["title"], "Second source row");
    popular.assert_calls(1);
    view.assert_calls(0);
    playurl.assert_calls(0);

    let selected_bvid = json["items"][0]["bvid"]
        .as_str()
        .context("first popular item should include its BVID")?;
    let plan = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg(selected_bvid)
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(plan)?;
    assert!(stderr.contains("must not be requested while listing"));
    view.assert_calls(1);
    playurl.assert_calls(1);
    Ok(())
}

#[test]
fn popular_human_output_shows_targets_and_keeps_page_size_for_continuation() -> anyhow::Result<()> {
    let server = MockServer::start();
    let popular = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/popular")
            .query_param("pn", "4")
            .query_param("ps", "3");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "no_more": false,
                "list": [{
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "title": "Human row",
                    "owner": {"name": "Creator"},
                    "stat": {"view": 99}
                }]
            }
        }));
    });

    let output = String::from_utf8(
        bbdown_command()?
            .arg("--api-base")
            .arg(server.base_url())
            .arg("popular")
            .arg("--page")
            .arg("4")
            .arg("--page-size")
            .arg("3")
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )?;
    assert!(output.contains("requested page: 4"));
    assert!(output.contains("requested page size: 3"));
    assert!(output.contains("rows: 1"));
    assert!(output.contains("1. source-order target=BV1Q541167Qg / av455017605"));
    assert!(output.contains("author=Creator title=Human row"));
    assert!(output.contains("stats: view=99"));
    assert!(output.contains("next page: 5 (keep --page-size 3)"));
    popular.assert_calls(1);
    Ok(())
}

#[test]
fn popular_ignores_credential_profile_preflight_resolver_and_proxy_configuration()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let popular = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/popular")
            .query_param("pn", "1")
            .query_param("ps", "20")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"no_more": true, "list": []}
        }));
    });
    let nav = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(500);
    });

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--resolver")
        .arg("unknown-resolver")
        .arg("--restricted-area-proxy")
        .arg("not a valid proxy")
        .arg("--restricted-api-proxy")
        .arg("not a valid api proxy")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("popular")
        .arg("--json")
        .assert()
        .success();

    assert_eq!(fs::read(&credential_file)?, sentinel);
    popular.assert_calls(1);
    nav.assert_calls(0);
    Ok(())
}

#[test]
fn popular_rejects_invalid_and_missing_pagination_before_network_requests() -> anyhow::Result<()> {
    let server = MockServer::start();
    let popular = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/popular");
        then.status(500);
    });

    for args in [
        vec!["popular", "--page", "0"],
        vec!["popular", "--page-size", "0"],
        vec!["popular", "--page-size", "21"],
        vec!["popular", "--page"],
        vec!["popular", "--page-size"],
    ] {
        let mut command = bbdown_command()?;
        command
            .arg("--api-base")
            .arg(server.base_url())
            .args(args)
            .assert()
            .failure();
    }
    popular.assert_calls(0);

    let help = bbdown_command()?
        .args(["popular", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(help)?;
    assert!(help.contains("--page <PAGE>"));
    assert!(help.contains("--page-size <PAGE_SIZE>"));
    assert!(help.contains("--json"));
    Ok(())
}

#[test]
fn popular_reports_an_unsupported_endpoint_response() -> anyhow::Result<()> {
    let server = MockServer::start();
    let unsupported = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/popular");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -404,
            "message": "unsupported endpoint"
        }));
    });

    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["popular", "--json"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("unsupported endpoint"));
    unsupported.assert_calls(1);
    Ok(())
}

#[test]
fn ranking_json_preserves_source_order_and_optional_metadata() -> anyhow::Result<()> {
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "note": "Results can change",
                "list": [
                    {
                        "aid": 455_017_605,
                        "bvid": "BV1Q541167Qg",
                        "title": "First source row",
                        "owner": {"mid": 42, "name": "First author"},
                        "duration": 73,
                        "pubdate": 1_700_000_000,
                        "pic": "https://example.test/cover.jpg",
                        "desc": "Description",
                        "tname": "Category",
                        "stat": {"view": 1234, "like": 56}
                    },
                    {
                        "aid": 170_001,
                        "title": "Second source row"
                    }
                ]
            }
        }));
    });
    let view = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/view");
        then.status(500);
    });
    let playurl = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(500);
    });
    let unexpected = mock_unexpected_request(&server);

    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["ranking", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["note"], "Results can change");
    assert_eq!(json["items"][0]["rank"], 1);
    assert_eq!(json["items"][0]["bvid"], "BV1Q541167Qg");
    assert_eq!(json["items"][0]["author"], "First author");
    assert_eq!(json["items"][0]["author_mid"], 42);
    assert_eq!(json["items"][0]["duration_seconds"], 73);
    assert_eq!(json["items"][0]["pub_time"], 1_700_000_000);
    assert_eq!(
        json["items"][0]["cover_url"],
        "https://example.test/cover.jpg"
    );
    assert_eq!(json["items"][0]["description"], "Description");
    assert_eq!(json["items"][0]["category_name"], "Category");
    assert_eq!(json["items"][0]["stats"]["view"], 1234);
    assert_eq!(json["items"][0]["stats"]["like"], 56);
    assert_eq!(json["items"][1]["rank"], 2);
    assert_eq!(json["items"][1]["bvid"], Value::Null);
    nav.assert_calls(1);
    ranking.assert_calls(1);
    view.assert_calls(0);
    playurl.assert_calls(0);
    unexpected.assert_calls(0);
    Ok(())
}

#[test]
fn ranking_max_response_bytes_allows_more_than_one_hundred_rows_and_rejects_default_overflow()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let long_description = "x".repeat(11_000);
    let list = (1..=101)
        .map(|index| {
            serde_json::json!({
                "aid": index,
                "title": format!("Source row {index}"),
                "desc": long_description.clone(),
            })
        })
        .collect::<Vec<_>>();
    let body = serde_json::json!({ "code": 0, "data": { "list": list } }).to_string();
    assert!(body.len() > DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).body(body.clone());
    });
    let unexpected = mock_unexpected_request(&server);

    let output = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["ranking", "--max-response-bytes", "2097152", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["items"].as_array().map(Vec::len), Some(101));
    assert_eq!(json["items"][0]["rank"], 1);
    assert_eq!(json["items"][0]["aid"], 1);
    assert_eq!(json["items"][100]["rank"], 101);
    assert_eq!(json["items"][100]["aid"], 101);

    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["ranking", "--json"])
        .assert()
        .failure()
        .stderr(predicates::str::contains(format!(
            "exceeded the configured {DEFAULT_RANKING_VIDEO_MAX_RESPONSE_BYTES}-byte limit"
        )));
    nav.assert_calls(2);
    ranking.assert_calls(2);
    unexpected.assert_calls(0);
    Ok(())
}

#[test]
fn ranking_human_output_shows_source_rank_targets_and_dynamic_scope() -> anyhow::Result<()> {
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "list": [
                    {"aid": 455_017_605, "bvid": "BV1Q541167Qg", "title": "Ranked row"},
                    {"aid": 170_001, "title": "No BVID row"}
                ]
            }
        }));
    });
    let unexpected = mock_unexpected_request(&server);
    let output = String::from_utf8(
        bbdown_command()?
            .arg("--api-base")
            .arg(server.base_url())
            .arg("ranking")
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )?;
    assert!(output.contains("dynamic full-site ranking metadata"));
    assert!(output.contains("1. target=BV1Q541167Qg / av455017605"));
    assert!(output.contains("2. target=av170001"));
    nav.assert_calls(1);
    ranking.assert_calls(1);
    unexpected.assert_calls(0);
    Ok(())
}

#[test]
fn ranking_ignores_invalid_credential_profile_preflight_resolver_and_proxy_configuration()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let nav = mock_ranking_nav(&server);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"list": []}
        }));
    });
    let unexpected = mock_unexpected_request(&server);

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--resolver")
        .arg("unknown-resolver")
        .arg("--restricted-area-proxy")
        .arg("not a valid proxy")
        .arg("--restricted-api-proxy")
        .arg("not a valid api proxy")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("ranking")
        .arg("--json")
        .assert()
        .success();

    assert_eq!(fs::read(&credential_file)?, sentinel);
    nav.assert_calls(1);
    ranking.assert_calls(1);
    unexpected.assert_calls(0);
    Ok(())
}

#[test]
fn ranking_rejects_unrelated_options_and_zero_timeout_before_network_requests() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(500);
    });
    for args in [
        vec!["ranking", "--page", "2"],
        vec!["ranking", "--type", "all"],
        vec!["ranking", "--max-response-bytes", "0"],
        vec!["ranking", "--max-response-bytes", "nope"],
        vec![
            "ranking",
            "--max-response-bytes",
            "999999999999999999999999999999999999",
        ],
    ] {
        bbdown_command()?
            .arg("--api-base")
            .arg(server.base_url())
            .args(args)
            .assert()
            .failure();
    }
    bbdown_command()?
        .arg("--request-timeout-seconds")
        .arg("0")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("ranking")
        .assert()
        .failure()
        .stderr(predicates::str::contains("greater than 0"));
    nav.assert_calls(0);
    ranking.assert_calls(0);
    Ok(())
}

#[test]
fn ranking_reports_an_unsupported_endpoint_response() -> anyhow::Result<()> {
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let unsupported = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -404,
            "message": "unsupported endpoint"
        }));
    });

    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["ranking", "--json"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("unsupported endpoint"));
    nav.assert_calls(1);
    unsupported.assert_calls(1);
    Ok(())
}

#[test]
fn ranking_bvid_can_be_passed_to_existing_plan_explicitly() -> anyhow::Result<()> {
    let server = MockServer::start();
    let nav = mock_ranking_nav(&server);
    let ranking = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/ranking/v2")
            .query_param("rid", "0")
            .query_param("type", "all")
            .query_param("web_location", "333.934")
            .query_param_exists("wts")
            .query_param_exists("w_rid")
            .query_param_count(".*", ".*", 5)
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "list": [{
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "title": "Listed only"
                }]
            }
        }));
    });
    let view = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 455_017_605,
                "bvid": "BV1Q541167Qg",
                "title": "Explicitly planned video",
                "owner": {"mid": 1, "name": "Planner"},
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    let playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "455017605")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://video.example/80.m4s",
                        "base_url": "https://video.example/80.m4s"
                    }],
                    "audio": []
                }
            }
        }));
    });
    let unexpected = mock_unexpected_request(&server);
    let listing = bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .args(["ranking", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&listing)?;
    let bvid = json["items"][0]["bvid"]
        .as_str()
        .context("ranking item should include its BVID")?;
    nav.assert_calls(1);
    ranking.assert_calls(1);
    view.assert_calls(0);
    playurl.assert_calls(0);
    unexpected.assert_calls(0);

    bbdown_command()?
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg(bvid)
        .arg("--json")
        .assert()
        .success();
    view.assert_calls(1);
    playurl.assert_calls(1);
    nav.assert_calls(1);
    ranking.assert_calls(1);
    Ok(())
}

#[test]
fn search_ignores_invalid_credential_store_and_selected_profile() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;

    let nav = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/nav")
            .header_missing("cookie")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    });
    let search = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "page": 1,
                "numResults": 1,
                "numPages": 1,
                "pagesize": 1,
                "result": [{
                    "type": "video",
                    "aid": 170_001,
                    "title": "Rust metadata result",
                    "author": "Creator"
                }]
            }
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("Rust")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["items"][0]["title"], "Rust metadata result");
    assert_eq!(fs::read(&credential_file)?, sentinel);
    nav.assert();
    search.assert();
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn timetable_json_and_human_output_use_metadata_route_without_credentials() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let timeline = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/web/timeline/v2")
            .query_param("season_type", "1")
            .query_param_missing("before")
            .query_param_missing("after")
            .query_param_missing("types")
            .header_missing("cookie")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "latest": [{
                    "episode_id": 701,
                    "season_id": 401,
                    "title": "Latest finale",
                    "pub_index": "12",
                    "pub_time": "Friday 23:00",
                    "pub_ts": 1_900_000_000,
                    "delay": 0,
                    "published": 1
                }],
                "timeline": [
                    {
                        "date": "10-19",
                        "date_ts": 1_900_000_000,
                        "day_of_week": 1,
                        "is_today": 1,
                        "episodes": [{
                            "episode_id": 702,
                            "season_id": 402,
                            "title": "Tonight's episode",
                            "pub_index": "3",
                            "pub_time": "23:30",
                            "pub_ts": 1_900_000_100,
                            "delay": 0,
                            "published": 1
                        }]
                    },
                    {
                        "date": "10-20",
                        "date_ts": 1_900_086_400,
                        "day_of_week": 2,
                        "is_today": 0,
                        "episodes": [{
                            "episode_id": 703,
                            "season_id": 403,
                            "title": "Upcoming episode",
                            "pub_index": "4",
                            "pub_time": "00:30",
                            "pub_ts": 1_900_086_500,
                            "delay": 1,
                            "delay_index": "4",
                            "delay_reason": "schedule update",
                            "published": 0
                        }, {
                            "season_id": 404,
                            "title": "Season without episode ID",
                            "pub_index": "1",
                            "pub_time": "01:00",
                            "pub_ts": 1_900_086_600,
                            "delay": 0,
                            "published": 0
                        }]
                    }
                ]
            }
        }));
    });
    let nav = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(500);
    });
    let refresh = server.mock(|when, then| {
        when.method(POST).path("/passport-login/web/cookie/refresh");
        then.status(500);
    });
    let playurl = server.mock(|when, then| {
        when.method(GET).path("/pgc/player/web/v2/playurl");
        then.status(500);
    });
    let season = server.mock(|when, then| {
        when.method(GET).path("/pgc/view/web/season");
        then.status(500);
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("timetable")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["kind"], "anime");
    assert_eq!(json["latest"][0]["episode_id"], 701);
    assert_eq!(json["days"][0]["date"], "10-19");
    assert_eq!(json["days"][0]["episodes"][0]["episode_id"], 702);
    assert_eq!(json["days"][1]["episodes"][0]["published"], false);
    assert_eq!(json["days"][1]["episodes"][0]["delayed"], true);
    assert_eq!(
        json["days"][1]["episodes"][0]["delay_reason"],
        "schedule update"
    );
    assert_eq!(json["days"][1]["episodes"][1]["episode_id"], Value::Null);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("timetable");
    let output = command.assert().success().get_output().stdout.clone();
    let human = String::from_utf8(output)?;
    assert!(human.contains("latest episodes:"));
    assert!(human.contains("ep701 ss401"));
    assert!(human.contains("10-19 (weekday 1, today)"));
    assert!(human.contains("ep702 ss402 index=3 time=23:30 status=published"));
    assert!(human.contains("ep703 ss403 index=4 time=00:30 status=not yet published"));
    assert!(human.contains("delay=index 4 reason=schedule update"));
    assert!(human.contains("ss404 (choose an episode from this season)"));
    assert_eq!(fs::read(&credential_file)?, sentinel);
    timeline.assert_calls(2);
    nav.assert_calls(0);
    refresh.assert_calls(0);
    playurl.assert_calls(0);
    season.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn pgc_index_list_preserves_server_page_and_opaque_filters_anonymously() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let list = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "2")
            .query_param("order", "2")
            .query_param("sort", "1")
            .query_param("page", "3")
            .query_param("pagesize", "7")
            .query_param("area", "-1")
            .query_param("style_id", "动作,奇幻")
            .query_param("release_date", "2019-01,2024-12")
            .query_param("season_status", "13")
            .header_missing("cookie")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_next": 1,
                "list": [{
                    "season_id": 41937,
                    "media_id": 28_338_128,
                    "first_ep": {"ep_id": 604_275},
                    "title": "Movie title",
                    "subTitle": "A subtitle",
                    "cover": "https://example.invalid/cover.jpg",
                    "index_show": "全1话",
                    "is_finish": 1,
                    "score": "9.2",
                    "order": "100万",
                    "season_status": 13,
                    "season_type": 2
                }],
                "num": 2,
                "size": 7,
                "total": 780
            }
        }));
    });
    let nav = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(500);
    });
    let preflight = server.mock(|when, then| {
        when.method(POST).path("/passport-login/web/cookie/refresh");
        then.status(500);
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("list")
        .arg("--type")
        .arg("movie")
        .arg("--page")
        .arg("3")
        .arg("--page-size")
        .arg("7")
        .arg("--order")
        .arg("play")
        .arg("--ascending")
        .arg("--area=-1")
        .arg("--style")
        .arg("动作,奇幻")
        .arg("--release-date")
        .arg("2019-01,2024-12")
        .arg("--season-status")
        .arg("13")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["kind"], "movie");
    assert_eq!(json["page"], 2);
    assert_eq!(json["page_size"], 7);
    assert_eq!(json["has_next"], true);
    assert_eq!(json["next_page"], 3);
    assert_eq!(json["total"], 780);
    assert_eq!(json["items"][0]["season_id"], 41937);
    assert_eq!(json["items"][0]["media_id"], 28_338_128);
    assert_eq!(json["items"][0]["first_episode_id"], 604_275);
    assert_eq!(json["items"][0]["title"], "Movie title");
    assert_eq!(fs::read(&credential_file)?, sentinel);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("list")
        .arg("--page")
        .arg("3")
        .arg("--page-size")
        .arg("7")
        .arg("--ascending")
        .arg("--area=-1")
        .arg("--style")
        .arg("动作,奇幻")
        .arg("--release-date")
        .arg("2019-01,2024-12")
        .arg("--season-status")
        .arg("13");
    let human = String::from_utf8(command.assert().success().get_output().stdout.clone())?;
    assert!(human.contains("type: movie"));
    assert!(human.contains("next page: 3"));
    assert!(human.contains("ss41937 md28338128"));
    assert!(human.contains("first ep: ep604275"));
    assert!(human.contains("select a season explicitly"));
    list.assert_calls(2);
    nav.assert_calls(0);
    preflight.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_index_filters_exposes_service_choices_without_credentials() -> anyhow::Result<()> {
    let server = MockServer::start();
    let conditions = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/season/index/condition")
            .query_param("type", "1")
            .query_param("season_type", "5")
            .header_missing("cookie")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "filter": [{
                    "field": "area",
                    "name": "地区",
                    "values": [
                        {"keyword": "-1", "name": "全部"},
                        {"keyword": "jp", "name": "日本"}
                    ]
                }],
                "order": [{"field": "2", "name": "播放数量", "sort": "0,1"}]
            }
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("filters")
        .arg("--type")
        .arg("tv")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["kind"], "tv");
    assert_eq!(json["filters"][0]["field"], "area");
    assert_eq!(json["filters"][0]["values"][0]["keyword"], "-1");
    assert_eq!(json["orders"][0]["sort"], "0,1");
    let mut command = bbdown_command()?;
    command
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("filters")
        .arg("--type")
        .arg("tv");
    let human = String::from_utf8(command.assert().success().get_output().stdout.clone())?;
    assert!(human.contains("全部 = -1"));
    assert!(human.contains("播放数量 (2) sort=0,1"));
    conditions.assert_calls(2);

    let mut help = bbdown_command()?;
    let output = help
        .arg("pgc-index")
        .arg("list")
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(output)?;
    for option in [
        "--type",
        "--page",
        "--page-size",
        "--order",
        "--ascending",
        "--area",
        "--style",
        "--release-date",
        "--season-status",
        "--json",
    ] {
        assert!(help.contains(option), "missing {option} in help: {help}");
    }
    Ok(())
}

fn configure_pgc_index_service_command(
    command: &mut Command,
    official_base: &str,
    service_base: &str,
    capability: &str,
    credential_file: &Path,
    args: &[&str],
) {
    command
        .args([
            "--pgc-base",
            official_base,
            "--pgc-metadata-service-base",
            service_base,
            "--pgc-metadata-service-capabilities",
            capability,
            "--credential-file",
        ])
        .arg(credential_file)
        .arg("--credential-profile")
        .arg("missing-profile")
        .arg("--credential-preflight")
        .arg("fail")
        .args(args)
        .env("BBDOWN_COOKIE", PGC_SERVICE_COOKIE_FIXTURE)
        .env("BBDOWN_ACCESS_KEY", SEARCH_PGC_RENEWED_ACCESS_KEY);
}

fn pgc_index_service_json(
    official_base: &str,
    service_base: &str,
    capability: &str,
    credential_file: &Path,
    args: &[&str],
) -> anyhow::Result<Value> {
    let mut command = bbdown_command()?;
    configure_pgc_index_service_command(
        &mut command,
        official_base,
        service_base,
        capability,
        credential_file,
        args,
    );
    Ok(serde_json::from_slice(
        &command.assert().success().get_output().stdout,
    )?)
}

fn mock_pgc_index_service_list_movie(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "2")
            .query_param("order", "2")
            .query_param("sort", "1")
            .query_param("page", "3")
            .query_param("pagesize", "7")
            .query_param("area", "-1")
            .query_param("style_id", "动作,奇幻")
            .query_param("release_date", "2019-01,2024-12")
            .query_param("season_status", "13")
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_next": 1,
                "list": [],
                "num": 3,
                "size": 7,
                "total": 780
            }
        }));
    })
}

fn mock_pgc_index_service_list_tv(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "5")
            .query_param("order", "0")
            .query_param("sort", "0")
            .query_param("page", "2")
            .query_param("pagesize", "4")
            .query_param_missing("area")
            .query_param_missing("style_id")
            .query_param_missing("release_date")
            .query_param_missing("season_status")
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_next": 0,
                "list": [],
                "num": 2,
                "size": 4,
                "total": 0
            }
        }));
    })
}

fn mock_pgc_index_service_filters<'a>(
    server: &'a MockServer,
    season_type: &str,
) -> httpmock::Mock<'a> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/condition")
            .query_param("type", "1")
            .query_param("season_type", season_type)
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        let data = if season_type == "2" {
            serde_json::json!({
                "filter": [],
                "order": [{"field": "2", "name": "播放数量", "sort": "0,1"}]
            })
        } else {
            serde_json::json!({
                "filter": [{
                    "field": "area",
                    "name": "地区",
                    "values": [{"keyword": "jp", "name": "日本"}]
                }],
                "order": []
            })
        };
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": 0, "data": data}));
    })
}

#[test]
fn pgc_index_service_cli_routes_list_for_movie_and_tv_with_prefix() -> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let service_base = format!("{}/service-prefix", service.base_url());
    let movie_list = mock_pgc_index_service_list_movie(&service);
    let tv_list = mock_pgc_index_service_list_tv(&service);
    let official_list = official.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/result");
        then.status(500);
    });

    let movie = pgc_index_service_json(
        official.base_url().as_str(),
        &service_base,
        "index",
        &credential_file,
        &[
            "pgc-index",
            "list",
            "--type",
            "movie",
            "--page",
            "3",
            "--page-size",
            "7",
            "--order",
            "play",
            "--ascending",
            "--area=-1",
            "--style",
            "动作,奇幻",
            "--release-date",
            "2019-01,2024-12",
            "--season-status",
            "13",
            "--json",
        ],
    )?;
    assert_eq!(movie["kind"], "movie");
    assert_eq!(movie["page"], 3);
    assert_eq!(movie["page_size"], 7);
    assert_eq!(movie["next_page"], 4);

    let tv = pgc_index_service_json(
        official.base_url().as_str(),
        &service_base,
        "index",
        &credential_file,
        &[
            "pgc-index",
            "list",
            "--type",
            "tv",
            "--page",
            "2",
            "--page-size",
            "4",
            "--order",
            "updated",
            "--json",
        ],
    )?;
    assert_eq!(tv["kind"], "tv");
    assert_eq!(tv["page"], 2);
    assert_eq!(tv["page_size"], 4);
    assert_eq!(fs::read(&credential_file)?, sentinel);
    movie_list.assert();
    tv_list.assert();
    official_list.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_index_service_cli_routes_filters_for_movie_and_tv() -> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let service_base = format!("{}/service-prefix", service.base_url());
    let movie_filters = mock_pgc_index_service_filters(&service, "2");
    let tv_filters = mock_pgc_index_service_filters(&service, "5");
    let official_filters = official.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/condition");
        then.status(500);
    });
    for (kind, expected_filter) in [("movie", "orders"), ("tv", "filters")] {
        let json = pgc_index_service_json(
            official.base_url().as_str(),
            &service_base,
            "index",
            &credential_file,
            &["pgc-index", "filters", "--type", kind, "--json"],
        )?;
        assert_eq!(json["kind"], kind);
        assert!(json[expected_filter].is_array());
    }
    movie_filters.assert();
    tv_filters.assert();
    official_filters.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_index_service_cli_requires_capability_without_fallback() -> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let service_base = format!("{}/service-prefix", service.base_url());
    let mut undeclared_list = service.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/result");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": { "has_next": 0, "list": [], "num": 1, "size": 20, "total": 0 }
        }));
    });
    let mut undeclared_filters = service.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/condition");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": { "filter": [], "order": [] }
        }));
    });
    let official_list = official.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/result");
        then.status(500);
    });
    let official_filters = official.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/condition");
        then.status(500);
    });
    for args in [
        vec!["list", "--type", "movie"],
        vec!["filters", "--type", "tv"],
    ] {
        let stderr = bbdown_command()?
            .args([
                "--pgc-base",
                official.base_url().as_str(),
                "--pgc-metadata-service-base",
                &service_base,
                "--pgc-metadata-service-capabilities",
                "timetable",
                "pgc-index",
            ])
            .args(args)
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();
        assert!(String::from_utf8_lossy(&stderr).contains("does not declare the index capability"));
    }
    undeclared_list.assert_calls(0);
    undeclared_filters.assert_calls(0);
    undeclared_list.delete();
    undeclared_filters.delete();
    official_list.assert_calls(0);
    official_filters.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_index_service_cli_redacts_status_body_without_fallback() -> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let service_base = format!("{}/service-prefix", service.base_url());
    let error_body = "private-index-service-error-marker";
    let failed = service.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "2")
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        then.status(502).body(error_body);
    });
    let official_list = official.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/result");
        then.status(500);
    });
    let stderr = bbdown_command()?
        .args([
            "--pgc-base",
            official.base_url().as_str(),
            "--pgc-metadata-service-base",
            &service_base,
            "--pgc-metadata-service-capabilities",
            "index",
            "pgc-index",
            "list",
            "--json",
        ])
        .env("BBDOWN_COOKIE", PGC_SERVICE_COOKIE_FIXTURE)
        .env("BBDOWN_ACCESS_KEY", SEARCH_PGC_RENEWED_ACCESS_KEY)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(stderr)?;
    assert!(stderr.contains("PGC metadata service index returned HTTP 502"));
    assert!(!stderr.contains(error_body));
    failed.assert();
    official_list.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_index_service_cli_help_and_invalid_capability_are_clear() -> anyhow::Result<()> {
    let service = MockServer::start();
    let help = bbdown_command()?
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(help)?;
    assert!(help.contains("season,media-review,timetable,index"));
    assert!(help.contains("and/or index"));
    let stderr = bbdown_command()?
        .args([
            "--pgc-metadata-service-base",
            service.base_url().as_str(),
            "--pgc-metadata-service-capabilities",
            "unknown",
            "pgc-index",
            "filters",
        ])
        .env("BBDOWN_COOKIE", PGC_SERVICE_COOKIE_FIXTURE)
        .env("BBDOWN_ACCESS_KEY", SEARCH_PGC_RENEWED_ACCESS_KEY)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(
        String::from_utf8(stderr)?.contains("expected season, media-review, timetable, or index")
    );
    Ok(())
}

#[test]
fn pgc_index_defaults_to_first_movie_page_without_unspecified_filters() -> anyhow::Result<()> {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "2")
            .query_param("order", "2")
            .query_param("sort", "0")
            .query_param("page", "1")
            .query_param("pagesize", "20")
            .query_param_missing("area")
            .query_param_missing("style_id")
            .query_param_missing("release_date")
            .query_param_missing("season_status");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_next": 0,
                "list": [],
                "num": 1,
                "size": 20,
                "total": 0
            }
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("list")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["kind"], "movie");
    assert_eq!(json["page"], 1);
    assert_eq!(json["page_size"], 20);
    assert_eq!(json["items"], serde_json::json!([]));
    list.assert();
    Ok(())
}

#[test]
fn invalid_pgc_index_options_fail_before_any_metadata_request() -> anyhow::Result<()> {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/result");
        then.status(500);
    });
    let conditions = server.mock(|when, then| {
        when.method(GET).path("/pgc/season/index/condition");
        then.status(500);
    });
    let invalid = [
        vec!["movie", "--order", "danmaku"],
        vec!["movie", "--order", "follow"],
        vec!["tv", "--order", "release-date"],
        vec!["tv", "--order", "score", "--ascending"],
    ];
    for options in invalid {
        let mut command = bbdown_command()?;
        command
            .arg("--pgc-base")
            .arg(server.base_url())
            .arg("pgc-index")
            .arg("list")
            .arg("--type")
            .arg(options[0]);
        for option in &options[1..] {
            command.arg(option);
        }
        let stderr = command.assert().failure().get_output().stderr.clone();
        assert!(String::from_utf8(stderr)?.contains("not supported"));
    }
    for invalid_size in ["0", "21"] {
        let mut command = bbdown_command()?;
        command
            .arg("--pgc-base")
            .arg(server.base_url())
            .arg("pgc-index")
            .arg("list")
            .arg("--page-size")
            .arg(invalid_size);
        command.assert().failure();
    }
    let mut missing_filter = bbdown_command()?;
    missing_filter
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("list")
        .arg("--area")
        .arg("--json");
    missing_filter.assert().failure();
    list.assert_calls(0);
    conditions.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn pgc_index_first_episode_flows_through_existing_proxy_download() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let media_bytes: Vec<u8> = (0_u8..=250).cycle().take(64 * 1024).collect();
    let origin = RangeMediaServer::start(media_bytes.clone())?;
    let media_url = format!("http://{}/selected-index-video.m4s?mock=1", origin.host);
    let index = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/season/index/result")
            .query_param("type", "1")
            .query_param("season_type", "5");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_next": 0,
                "list": [{
                    "season_id": 904,
                    "media_id": 9004,
                    "first_ep": {"ep_id": 1701},
                    "title": "Selected TV season",
                    "subTitle": "Season subtitle",
                    "index_show": "第1话",
                    "is_finish": 1,
                    "season_type": 5
                }, {
                    "season_id": 905,
                    "media_id": 9005,
                    "first_ep": {"ep_id": 1702},
                    "title": "Unselected TV season",
                    "index_show": "第1话",
                    "season_type": 5
                }],
                "num": 1,
                "size": 2,
                "total": 2
            }
        }));
    });
    let season = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1701");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 904,
                "title": "Selected season",
                "episodes": [{
                    "aid": 90,
                    "bvid": "BV1aa",
                    "cid": 9041,
                    "id": 1701,
                    "ep_id": 1701,
                    "title": "1",
                    "long_title": "Selected episode"
                }]
            }
        }));
    });
    let unselected_season = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1702");
        then.status(500);
    });
    let official = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1701");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy = server.mock(|when, then| {
        when.method(GET)
            .path("/timeline-proxy/pgc/player/web/playurl")
            .query_param("ep_id", "1701")
            .query_param("area", "hk")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{"id": 80, "baseUrl": media_url, "base_url": media_url}],
                "audio": []
            }
        }));
    });
    let ugc_view = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/view");
        then.status(500);
    });
    let ugc_playurl = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(500);
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "90")
            .query_param("cid", "9041");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("pgc-index")
        .arg("list")
        .arg("--type")
        .arg("tv")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let selected_episode = json["items"][0]["first_episode_id"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("PGC index first episode ID was missing"))?;
    assert_eq!(selected_episode, 1701);
    assert_eq!(json["items"][1]["season_id"], 905);
    index.assert();

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-api-proxy")
        .arg(format!("hk={}/timeline-proxy", server.base_url()))
        .arg("plan")
        .arg(format!("ep{selected_episode}"))
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let plan: Value = serde_json::from_slice(&output)?;
    assert_eq!(plan["entries"][0]["epid"], selected_episode);
    assert_eq!(plan["entries"][0]["source"], "pgc_proxy");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-api-proxy")
        .arg(format!("hk={}/timeline-proxy", server.base_url()))
        .arg("download")
        .arg(format!("ep{selected_episode}"))
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--cdn-host")
        .arg(&origin.host)
        .arg("--json");
    let output = command.output()?;
    if !output.status.success() {
        anyhow::bail!(
            "mock PGC index episode download failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    let downloaded = downloaded_file_path(&report, "video")?;
    assert_eq!(fs::read(downloaded)?, media_bytes);
    season.assert_calls(2);
    official.assert_calls(2);
    unselected_season.assert_calls(0);
    proxy.assert_calls(2);
    ugc_view.assert_calls(0);
    ugc_playurl.assert_calls(0);
    Ok(())
}

#[test]
fn timetable_guochuang_uses_its_supported_category_and_help_is_bounded() -> anyhow::Result<()> {
    let server = MockServer::start();
    let timeline = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/web/timeline/v2")
            .query_param("season_type", "4")
            .query_param_missing("before")
            .query_param_missing("after")
            .query_param_missing("types");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": { "latest": [], "timeline": [] }
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("timetable")
        .arg("--type")
        .arg("guochuang")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["kind"], "guochuang");
    assert_eq!(json["latest"], serde_json::json!([]));
    assert_eq!(json["days"], serde_json::json!([]));
    timeline.assert();

    let mut help = bbdown_command()?;
    let output = help
        .arg("timetable")
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(output)?;
    assert!(help.contains("--type"));
    assert!(help.contains("anime"));
    assert!(help.contains("guochuang"));
    assert!(help.contains("--json"));
    assert!(!help.contains("--before"));
    assert!(!help.contains("--after"));

    let output = bbdown_command()?
        .arg("--help")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let global_help = String::from_utf8(output)?;
    assert!(global_help.contains("season,media-review,timetable,index"));
    assert!(global_help.contains("and/or index"));

    let mut invalid = bbdown_command()?;
    let output = invalid
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("timetable")
        .arg("--type")
        .arg("film")
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(output)?;
    assert!(stderr.contains("invalid value 'film'"));
    timeline.assert_calls(1);
    Ok(())
}

#[test]
fn pgc_timetable_service_cli_routes_both_kinds_anonymously_with_prefix() -> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let anime = service.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/web/timeline/v2")
            .query_param("season_type", "1")
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": { "latest": [], "timeline": [] }
        }));
    });
    let guochuang = service.mock(|when, then| {
        when.method(GET)
            .path("/service-prefix/pgc/web/timeline/v2")
            .query_param("season_type", "4")
            .header_missing("cookie")
            .header_missing("authorization")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": { "latest": [], "timeline": [] }
        }));
    });
    let official_timetable = official.mock(|when, then| {
        when.method(GET).path("/pgc/web/timeline/v2");
        then.status(500);
    });

    for kind in ["anime", "guochuang"] {
        let mut command = bbdown_command()?;
        command
            .arg("--pgc-base")
            .arg(official.base_url())
            .arg("--pgc-metadata-service-base")
            .arg(format!("{}/service-prefix", service.base_url()))
            .args([
                "--pgc-metadata-service-capabilities",
                "timetable",
                "--credential-file",
            ])
            .arg(&credential_file)
            .arg("timetable")
            .arg("--type")
            .arg(kind)
            .arg("--json")
            .env("BBDOWN_COOKIE", PGC_SERVICE_COOKIE_FIXTURE)
            .env("BBDOWN_ACCESS_KEY", SEARCH_PGC_RENEWED_ACCESS_KEY)
            .assert()
            .success();
    }

    assert_eq!(fs::read(&credential_file)?, sentinel);
    anime.assert();
    guochuang.assert();
    official_timetable.assert_calls(0);
    Ok(())
}

#[test]
fn pgc_timetable_service_cli_requires_declared_capability_and_hides_error_body()
-> anyhow::Result<()> {
    let service = MockServer::start();
    let official = MockServer::start();
    let mut undeclared = service.mock(|when, then| {
        when.method(GET).path("/pgc/web/timeline/v2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": { "latest": [], "timeline": [] }
        }));
    });
    let official_timetable = official.mock(|when, then| {
        when.method(GET).path("/pgc/web/timeline/v2");
        then.status(500);
    });
    let missing_capability = bbdown_command()?
        .args([
            "--pgc-base",
            official.base_url().as_str(),
            "--pgc-metadata-service-base",
            service.base_url().as_str(),
            "--pgc-metadata-service-capabilities",
            "season",
            "timetable",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(
        String::from_utf8_lossy(&missing_capability)
            .contains("does not declare the timetable capability")
    );
    undeclared.assert_calls(0);
    undeclared.delete();
    official_timetable.assert_calls(0);

    let error_body = "private-service-error-body-marker";
    let failed = service.mock(|when, then| {
        when.method(GET)
            .path("/pgc/web/timeline/v2")
            .query_param("season_type", "1");
        then.status(502).body(error_body);
    });
    let failure = bbdown_command()?
        .args([
            "--pgc-metadata-service-base",
            service.base_url().as_str(),
            "--pgc-metadata-service-capabilities",
            "timetable",
            "timetable",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let failure = String::from_utf8(failure)?;
    assert!(failure.contains("PGC metadata service timetable returned HTTP 502"));
    assert!(!failure.contains(error_body));
    failed.assert();
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn timetable_episode_reference_reaches_the_existing_pgc_proxy_route() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let media_bytes: Vec<u8> = (0_u8..=250).cycle().take(64 * 1024).collect();
    let origin = RangeMediaServer::start(media_bytes.clone())?;
    let media_url = format!("http://{}/signed/video.m4s?mock=1", origin.host);
    let timetable = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/web/timeline/v2")
            .query_param("season_type", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "latest": [],
                "timeline": [{
                    "date": "10-19",
                    "date_ts": 1_900_000_000,
                    "day_of_week": 1,
                    "is_today": 1,
                    "episodes": [{
                        "episode_id": 1701,
                        "season_id": 904,
                        "title": "Chosen episode",
                        "pub_index": "7",
                        "pub_time": "21:00",
                        "pub_ts": 1_900_000_100,
                        "delay": 0,
                        "published": 1
                    }, {
                        "episode_id": 1702,
                        "season_id": 905,
                        "title": "Unselected episode",
                        "pub_index": "1",
                        "pub_time": "22:00",
                        "pub_ts": 1_900_000_200,
                        "delay": 0,
                        "published": 1
                    }]
                }]
            }
        }));
    });
    let season = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1701");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 904,
                "title": "Chosen season",
                "episodes": [{
                    "aid": 90,
                    "bvid": "BV1aa",
                    "cid": 9041,
                    "id": 1701,
                    "ep_id": 1701,
                    "title": "7",
                    "long_title": "Chosen episode"
                }]
            }
        }));
    });
    let unselected_season = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1702");
        then.status(500);
    });
    let official = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1701");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy = server.mock(|when, then| {
        when.method(GET)
            .path("/timeline-proxy/pgc/player/web/playurl")
            .query_param("ep_id", "1701")
            .query_param("area", "hk")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": media_url,
                    "base_url": media_url
                }],
                "audio": []
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "90")
            .query_param("cid", "9041");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("timetable")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let selected_episode = json["days"][0]["episodes"][0]["episode_id"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("timetable episode ID was missing"))?;
    assert_eq!(selected_episode, 1701);
    timetable.assert();

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-api-proxy")
        .arg(format!("hk={}/timeline-proxy", server.base_url()))
        .arg("plan")
        .arg(format!("ep{selected_episode}"))
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let plan: Value = serde_json::from_slice(&output)?;
    assert_eq!(plan["entries"][0]["epid"], selected_episode);
    assert_eq!(plan["entries"][0]["source"], "pgc_proxy");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-api-proxy")
        .arg(format!("hk={}/timeline-proxy", server.base_url()))
        .arg("download")
        .arg(format!("ep{selected_episode}"))
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--cdn-host")
        .arg(&origin.host)
        .arg("--json");
    let output = command.output()?;
    if !output.status.success() {
        anyhow::bail!(
            "mock timetable episode download failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    let downloaded = downloaded_file_path(&report, "video")?;
    assert_eq!(fs::read(downloaded)?, media_bytes);
    season.assert_calls(2);
    official.assert_calls(2);
    unselected_season.assert_calls(0);
    proxy.assert_calls(2);
    Ok(())
}

#[test]
fn invalid_search_shorthand_fails_before_credential_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let nav = mock_search_nav(&server);
    let invalid_inputs = [
        "search:!'()*".to_owned(),
        format!("search:{}", "x".repeat(201)),
        "search:Rust\nterm".to_owned(),
    ];

    for preflight in ["fail", "renew"] {
        for subcommand in ["plan", "playback", "download"] {
            for input in &invalid_inputs {
                let mut command = bbdown_command()?;
                command
                    .arg("--credential-file")
                    .arg(&credential_file)
                    .arg("--api-base")
                    .arg(server.base_url())
                    .arg("--playurl-mode")
                    .arg("app")
                    .arg("--credential-preflight")
                    .arg(preflight)
                    .arg(subcommand)
                    .arg(input)
                    .arg("--select")
                    .arg("1");
                if subcommand == "download" {
                    command
                        .arg("--output-dir")
                        .arg(temp.path().join("downloads"));
                }
                let output = command.assert().failure().get_output().clone();
                let stderr = String::from_utf8(output.stderr)?;
                assert!(
                    stderr.contains("video search keyword"),
                    "expected search keyword validation for {input:?}, got: {stderr}"
                );
                assert!(
                    !stderr.contains("credential"),
                    "unexpected credential error: {stderr}"
                );
                assert_eq!(fs::read(&credential_file)?, sentinel);
            }
        }
    }
    nav.assert_calls(0);
    Ok(())
}

#[test]
fn oversized_search_selection_fails_before_credential_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let nav = mock_search_nav(&server);
    let out_of_bounds =
        format!("video search result indices must be between 1 and {VIDEO_SEARCH_MAX_ITEMS}");
    let invalid_selectors = [
        ("21", out_of_bounds.as_str()),
        ("1,21", out_of_bounds.as_str()),
        ("19-21", out_of_bounds.as_str()),
        ("0", "index selections are 1-based"),
        ("1,,2", "invalid index selection"),
    ];

    for preflight in ["fail", "renew"] {
        for subcommand in ["plan", "playback", "download"] {
            for (selector, expected_error) in invalid_selectors {
                let mut command = bbdown_command()?;
                command
                    .arg("--credential-file")
                    .arg(&credential_file)
                    .arg("--api-base")
                    .arg(server.base_url())
                    .arg("--playurl-mode")
                    .arg("app")
                    .arg("--credential-preflight")
                    .arg(preflight)
                    .arg(subcommand)
                    .arg("search:Rust")
                    .arg("--select")
                    .arg(selector);
                if subcommand == "download" {
                    command
                        .arg("--output-dir")
                        .arg(temp.path().join("downloads"));
                }
                let output = command.assert().failure().get_output().clone();
                let stderr = String::from_utf8(output.stderr)?;
                assert!(
                    stderr.contains(expected_error),
                    "expected selector validation for {selector:?}, got: {stderr}"
                );
                assert!(
                    !stderr.contains("credential"),
                    "unexpected credential error: {stderr}"
                );
                assert_eq!(fs::read(&credential_file)?, sentinel);
            }
        }
    }
    nav.assert_calls(0);
    Ok(())
}

#[test]
fn search_index_twenty_reaches_preflight_as_a_valid_boundary() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"malformed credential data that must remain untouched";
    fs::write(&credential_file, sentinel)?;
    let nav = mock_search_nav(&server);

    for preflight in ["fail", "renew"] {
        for subcommand in ["plan", "playback", "download"] {
            let mut command = bbdown_command()?;
            command
                .arg("--credential-file")
                .arg(&credential_file)
                .arg("--api-base")
                .arg(server.base_url())
                .arg("--playurl-mode")
                .arg("app")
                .arg("--credential-preflight")
                .arg(preflight)
                .arg(subcommand)
                .arg("search:Rust")
                .arg("--select")
                .arg(VIDEO_SEARCH_MAX_ITEMS.to_string());
            if subcommand == "download" {
                command
                    .arg("--output-dir")
                    .arg(temp.path().join("downloads"));
            }
            let output = command.assert().failure().get_output().clone();
            let stderr = String::from_utf8(output.stderr)?;
            assert!(
                stderr.contains("failed to load credential profiles"),
                "expected malformed store to fail after valid boundary selection, got: {stderr}"
            );
            assert!(
                !stderr.contains("video search result indices must be between 1 and"),
                "boundary index was rejected: {stderr}"
            );
            assert_eq!(fs::read(&credential_file)?, sentinel);
        }
    }
    nav.assert_calls(0);
    Ok(())
}

#[test]
fn search_human_output_shows_result_indexes_and_continuation() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "猫s")
            .query_param("page", "2")
            .query_param("order", "click")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "page": 2,
                "pages": 3,
                "numResults": 21,
                "numPages": 3,
                "pagesize": 1,
                "result": [{
                    "type": "video",
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "title": "猫咪",
                    "author": "Creator",
                    "duration": "00:10"
                }]
            }
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("猫's")
        .arg("--page")
        .arg("2")
        .arg("--order")
        .arg("click");
    let output = String::from_utf8(command.assert().success().get_output().stdout.clone())?;
    assert!(output.contains("page: 2"));
    assert!(output.contains("total: 21"));
    assert!(output.contains("next page: 3"));
    assert!(output.contains("1. bvid=BV1Q541167Qg"));
    assert!(output.contains("creator=Creator"));
    assert!(output.contains("title=猫咪"));
    assert!(output.contains(
        "bbdown plan 'https://search.bilibili.com/video?keyword=%E7%8C%AB%27s&page=2&order=click' --select INDEX"
    ));
    Ok(())
}

#[test]
fn search_empty_results_and_invalid_page_are_bounded() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let nav = mock_search_nav(&server);
    let search = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "nothing")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
                "data": {"page": 1, "pages": 0, "numResults": 0, "numPages": 0, "pagesize": 20, "result": []}
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("nothing")
        .arg("--json");
    let json: Value =
        serde_json::from_slice(&command.assert().success().get_output().stdout.clone())?;
    assert_eq!(json["items"], serde_json::json!([]));
    assert_eq!(json["next_page"], Value::Null);
    search.assert();

    let mut invalid = bbdown_command()?;
    invalid
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("nothing")
        .arg("--page")
        .arg("0");
    invalid
        .assert()
        .failure()
        .stderr(predicates::str::contains("--page must be greater than 0"));
    nav.assert_calls(1);
    Ok(())
}

#[test]
fn search_reports_unsupported_api_base_response() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let nav = server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -1,
            "message": "unsupported endpoint"
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("keyword");
    command
        .assert()
        .failure()
        .stderr(predicates::str::contains("unsupported endpoint"));
    nav.assert();
    Ok(())
}

#[test]
fn search_rejects_oversized_upstream_page_size() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    let search = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 21,
                "numPages": 2,
                "pagesize": 21,
                "result": []
            }
        }));
    });
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("search")
        .arg("Rust");
    command.assert().failure().stderr(predicates::str::contains(
        "page size must be between 1 and 20",
    ));
    search.assert();
    Ok(())
}

#[test]
fn search_commands_require_selection_before_credential_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let sentinel = b"invalid credential store sentinel";
    fs::write(&credential_file, sentinel)?;
    let nav = mock_search_nav(&server);
    for preflight in ["fail", "renew"] {
        for subcommand in ["plan", "playback", "download"] {
            for selector in [None, Some("latest"), Some("current"), Some("episode:1")] {
                let mut command = bbdown_command()?;
                command
                    .arg("--credential-file")
                    .arg(&credential_file)
                    .arg("--api-base")
                    .arg(server.base_url())
                    .arg("--playurl-mode")
                    .arg("app")
                    .arg("--credential-preflight")
                    .arg(preflight)
                    .arg(subcommand)
                    .arg("search:Rust");
                if let Some(selector) = selector {
                    command.arg("--select").arg(selector);
                }
                if subcommand == "download" {
                    command
                        .arg("--output-dir")
                        .arg(temp.path().join("downloads"));
                }
                let output = command.assert().failure().get_output().clone();
                let stderr = String::from_utf8(output.stderr)?;
                if selector.is_none() {
                    assert!(stderr.contains(
                        "video search links require an explicit selection in non-interactive mode"
                    ));
                } else {
                    assert!(stderr.contains(
                        "video search requires an explicit numeric, range, or all selection"
                    ));
                    assert!(!stderr.contains("video search links require an explicit selection"));
                }
                assert!(!stderr.contains("credential preflight failed"));
                assert!(!stderr.contains("failed to load credential profiles"));
                assert_eq!(fs::read(&credential_file)?, sentinel);
            }
        }
    }
    nav.assert_calls(0);
    Ok(())
}

#[test]
fn plan_search_with_explicit_selection_keeps_normal_hydration() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    let search = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "page": 1,
                "numResults": 1,
                "numPages": 1,
                "pagesize": 1,
                "result": [{"type": "video", "aid": 170_001, "title": "Selected result"}]
            }
        }));
    });
    mock_video_stream_plan_endpoints(&server);

    for selector in ["1", "1-1", "all"] {
        let output = bbdown_command()?
            .arg("--credential-file")
            .arg(&credential_file)
            .arg("--api-base")
            .arg(server.base_url())
            .arg("--credential-preflight")
            .arg("fail")
            .arg("plan")
            .arg("search:Rust")
            .arg("--select")
            .arg(selector)
            .arg("--json")
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let plan: Value = serde_json::from_slice(&output)?;
        assert_eq!(plan["title"], "Search: Rust");
        assert_eq!(plan["entries"].as_array().map(Vec::len), Some(1));
        assert_eq!(plan["entries"][0]["aid"], 170_001);
        assert_eq!(plan["entries"][0]["title"], "Mock video");
    }
    search.assert_calls(3);
    Ok(())
}

#[test]
fn info_search_range_selection_hydrates_only_selected_results() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 2,
                "numPages": 1,
                "pagesize": 2,
                "result": [
                    {"type": "video", "aid": 455_017_605, "bvid": "BV1Q541167Qg", "title": "First"},
                    {"type": "video", "aid": 170_002, "title": "Second"}
                ]
            }
        }));
    });
    let unselected = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(500);
    });
    let selected = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170002");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_002,
                "title": "Hydrated second",
                "desc": "description",
                "owner": {"mid": 2, "name": "Selected creator"},
                "pages": [{"page": 1, "cid": 22, "part": "Main", "duration": 42}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170002");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": 0, "data": []}));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("search:Rust")
        .arg("--select")
        .arg("2")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert!(serde_json::to_string(&json)?.contains("Hydrated second"));
    selected.assert();
    unselected.assert_calls(0);
    Ok(())
}

#[test]
fn info_search_accepts_numeric_range_selection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_search_nav(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 2,
                "numPages": 1,
                "pagesize": 2,
                "result": [
                    {"type": "video", "aid": 455_017_605, "bvid": "BV1Q541167Qg", "title": "First"},
                    {"type": "video", "aid": 170_002, "title": "Second"}
                ]
            }
        }));
    });
    let first = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 455_017_605,
                "bvid": "BV1Q541167Qg",
                "title": "First hydrated",
                "owner": {"mid": 1, "name": "First creator"},
                "pages": [{"page": 1, "cid": 11, "part": "Main", "duration": 10}]
            }
        }));
    });
    let second = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170002");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_002,
                "title": "Second hydrated",
                "owner": {"mid": 2, "name": "Second creator"},
                "pages": [{"page": 1, "cid": 22, "part": "Main", "duration": 20}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/x/tag/archive/tags");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": 0, "data": []}));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("search:Rust")
        .arg("--select")
        .arg("1-2")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    assert!(String::from_utf8(output)?.contains("First hydrated"));
    first.assert();
    second.assert();
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_search_hydrates_and_downloads_only_explicitly_selected_video() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_search_nav(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 2,
                "numPages": 1,
                "pagesize": 2,
                "result": [
                    {"type": "video", "aid": 170_002, "title": "Unselected result"},
                    {"type": "video", "aid": 170_001, "title": "Selected result"}
                ]
            }
        }));
    });
    let selected_view = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Selected video",
                "owner": {"mid": 1, "name": "Selected creator"},
                "pages": [{"page": 1, "cid": 11, "part": "Main", "duration": 3}]
            }
        }));
    });
    let unselected_view = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170002");
        then.status(500).body("unselected item must not hydrate");
    });
    let selected_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "11")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/selected-video.m4s", server.base_url()),
                        "base_url": format!("{}/selected-video.m4s", server.base_url())
                    }],
                    "audio": []
                }
            }
        }));
    });
    let unselected_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170002");
        then.status(500)
            .body("unselected item must not resolve playurl");
    });
    let selected_media = server.mock(|when, then| {
        when.method(GET).path("/selected-video.m4s");
        then.status(200).body("selected media bytes");
    });
    let unselected_media = server.mock(|when, then| {
        when.method(GET).path("/unselected-video.m4s");
        then.status(500)
            .body("unselected item must not download media");
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("search:Rust")
        .arg("--select")
        .arg("2")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let video_path = downloaded_file_path(&json, "video")?;
    assert_eq!(fs::read(video_path)?, b"selected media bytes");
    selected_view.assert();
    unselected_view.assert_calls(0);
    selected_playurl.assert();
    unselected_playurl.assert_calls(0);
    selected_media.assert();
    unselected_media.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_search_selected_pgc_uses_episode_and_restricted_area_proxy() -> anyhow::Result<()> {
    let api_server = MockServer::start();
    let pgc_server = MockServer::start();
    let proxy_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_search_nav(&api_server);
    let search = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 2,
                "numPages": 1,
                "pagesize": 2,
                "result": [
                    {
                        "type": "video",
                        "aid": 170_001,
                        "title": "Unselected UGC result"
                    },
                    {
                        "type": "video",
                        "aid": 455_017_605,
                        "bvid": "BV1Q541167Qg",
                        "title": "Selected PGC episode"
                    }
                ]
            }
        }));
    });
    let selected_view = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 455_017_605,
                "bvid": "BV1Q541167Qg",
                "title": "Selected PGC episode redirect",
                "redirect_url": "https://www.bilibili.com/bangumi/play/ep1000"
            }
        }));
    });
    let unselected_view = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(500).body("unselected item must not hydrate");
    });
    let episode_metadata = pgc_server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Selected PGC season",
                "episodes": [
                    {
                        "aid": 170_099,
                        "cid": 99,
                        "id": 999,
                        "ep_id": 999,
                        "title": "1",
                        "long_title": "Other episode"
                    },
                    {
                        "aid": 455_017_605,
                        "bvid": "BV1Q541167Qg",
                        "cid": 11,
                        "id": 1000,
                        "ep_id": 1000,
                        "title": "2",
                        "long_title": "Selected episode"
                    }
                ]
            }
        }));
    });
    let official_pgc_playurl = pgc_server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000")
            .query_param("avid", "455017605")
            .query_param("cid", "11")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy_pgc_playurl = proxy_server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("avid", "455017605")
            .query_param("cid", "11")
            .query_param("area", "hk")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": format!("{}/selected-pgc-video.m4s", proxy_server.base_url()),
                    "base_url": format!("{}/selected-pgc-video.m4s", proxy_server.base_url())
                }],
                "audio": []
            }
        }));
    });
    let ordinary_ugc_playurl = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "455017605");
        then.status(500)
            .body("selected result must use the PGC playurl route");
    });
    let unselected_ugc_playurl = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001");
        then.status(500)
            .body("unselected UGC must not resolve playurl");
    });
    let selected_media = proxy_server.mock(|when, then| {
        when.method(GET).path("/selected-pgc-video.m4s");
        then.status(200).body("selected PGC media bytes");
    });
    let unselected_media = proxy_server.mock(|when, then| {
        when.method(GET).path("/unselected-ugc-video.m4s");
        then.status(500)
            .body("unselected item must not download media");
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--api-base")
        .arg(api_server.base_url())
        .arg("--pgc-base")
        .arg(pgc_server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", proxy_server.base_url()))
        .arg("download")
        .arg("search:Rust")
        .arg("--select")
        .arg("2")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let video_path = downloaded_file_path(&json, "video")?;
    assert_eq!(fs::read(video_path)?, b"selected PGC media bytes");

    search.assert_calls(1);
    selected_view.assert_calls(1);
    unselected_view.assert_calls(0);
    episode_metadata.assert_calls(1);
    official_pgc_playurl.assert_calls(1);
    proxy_pgc_playurl.assert_calls(1);
    ordinary_ugc_playurl.assert_calls(0);
    unselected_ugc_playurl.assert_calls(0);
    selected_media.assert_calls(1);
    unselected_media.assert_calls(0);
    Ok(())
}

fn mock_ranking_nav(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/nav")
            .query_param_missing("access_key")
            .header_missing("cookie")
            .header_missing("authorization");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    })
}

fn mock_unexpected_request(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.any_request();
        then.status(500).body("unexpected request");
    })
}

fn mock_search_nav(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    })
}

#[test]
fn info_json_resolves_mock_video() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "desc": "Mock description",
                "owner": {"mid": 1, "name": "Tester"},
                "pages": [{"page": 1, "cid": 2, "part": "Main", "duration": 3}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": [{"tag_id": 9, "tag_name": "mock"}]
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["video"]["title"], "Mock video");
    assert_eq!(json["video"]["tags"][0]["name"], "mock");
    Ok(())
}

#[test]
fn info_json_applies_video_index_range_selection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock multi page video",
                "pages": [
                    {"page": 1, "cid": 11, "part": "P1"},
                    {"page": 2, "cid": 22, "part": "P2"},
                    {"page": 3, "cid": 33, "part": "P3"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": []
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("av170001")
        .arg("--select")
        .arg("2-3,1")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["video"]["pages"].as_array().map(Vec::len), Some(3));
    assert_eq!(json["video"]["pages"][0]["title"], "P2");
    assert_eq!(json["video"]["pages"][1]["title"], "P3");
    assert_eq!(json["video"]["pages"][2]["title"], "P1");
    Ok(())
}

#[test]
fn info_preserves_pgc_season_groups_across_selection_modes() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_grouped_pgc_season(&server);

    let all = run_pgc_info(&server, &credential_file, Some("all"), true)?;
    assert_eq!(
        all["season"]["season"]["episodes"].as_array().map(Vec::len),
        Some(5)
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"]
            .as_array()
            .map(Vec::len),
        Some(5)
    );
    let episode_indices = all["season"]["season"]["episodes"]
        .as_array()
        .context("season episodes should be an array")?
        .iter()
        .map(|episode| {
            episode["index"]
                .as_u64()
                .context("episode index should be an integer")
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    assert_eq!(episode_indices, vec![1, 2, 3, 4, 5]);
    assert_eq!(all["season"]["season"]["episode_groups"][0]["kind"], "main");
    assert_eq!(
        all["season"]["season"]["episode_groups"][0]["source_id"],
        Value::Null
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][0]["title"],
        Value::Null
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][0]["episode_positions"],
        serde_json::json!([0, 1])
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][1]["source_id"],
        "8"
    );
    assert_eq!(all["season"]["season"]["episode_groups"][1]["title"], "");
    assert_eq!(
        all["season"]["season"]["episode_groups"][1]["episode_positions"],
        serde_json::json!([2])
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][2]["title"],
        "Extras"
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][3]["title"],
        "Extras"
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][4]["title"],
        Value::Null
    );
    assert_eq!(
        all["season"]["season"]["episode_groups"][4]["episode_positions"],
        serde_json::json!([])
    );

    let latest = run_pgc_info(&server, &credential_file, Some("latest"), true)?;
    assert_eq!(
        latest["season"]["selected_episodes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(latest["season"]["selected_episodes"][0]["index"], 2);

    let exact_extra = run_pgc_info(&server, &credential_file, Some("episode:1003"), true)?;
    assert_eq!(
        exact_extra["season"]["selected_episodes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(exact_extra["season"]["selected_episodes"][0]["index"], 4);

    let numeric_extra = run_pgc_info(&server, &credential_file, Some("4"), true)?;
    assert_eq!(
        numeric_extra["season"]["selected_episodes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(numeric_extra["season"]["selected_episodes"][0]["index"], 4);

    let text = run_pgc_info_text(&server, &credential_file)?;
    assert!(text.contains("group: Main episodes"));
    assert!(text.contains("group: Extras"));
    assert!(text.contains("group: Section 1"));
    assert!(text.contains("episode 4: 4 (Commentary)"));
    assert!(text.contains("group: Section 4\n  (no episodes)"));
    Ok(())
}

fn mock_grouped_pgc_season(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Grouped season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Opening"},
                    {"aid": 11, "bvid": "BV1ab", "cid": 101, "id": 1001, "ep_id": 1001, "title": "2", "long_title": "Finale"}
                ],
                "section": [
                    {"id": 8, "title": "", "episodes": [
                        {"aid": 12, "bvid": "BV1ac", "cid": 102, "id": 1002, "ep_id": 1002, "title": "3", "long_title": "Interview"}
                    ]},
                    {"id": 9, "title": "Extras", "episodes": [
                        {"aid": 13, "bvid": "BV1ad", "cid": 103, "id": 1003, "ep_id": 1003, "title": "4", "long_title": "Commentary"}
                    ]},
                    {"id": 10, "title": "Extras", "episodes": [
                        {"aid": 14, "bvid": "BV1ae", "cid": 104, "id": 1004, "ep_id": 1004, "title": "5", "long_title": "Interview 2"}
                    ]},
                    {"id": 11, "episodes": []}
                ]
            }
        }));
    });
}

fn run_pgc_info(
    server: &MockServer,
    credential_file: &Path,
    selection: Option<&str>,
    json: bool,
) -> anyhow::Result<Value> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("info")
        .arg("ep1000");
    if let Some(selection) = selection {
        command.arg("--select").arg(selection);
    }
    if json {
        command.arg("--json");
    }
    let output = command.assert().success().get_output().stdout.clone();
    Ok(serde_json::from_slice(&output)?)
}

fn run_pgc_info_text(server: &MockServer, credential_file: &Path) -> anyhow::Result<String> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("info")
        .arg("ep1000");
    let output = command.assert().success().get_output().stdout.clone();
    Ok(String::from_utf8(output)?)
}

#[test]
fn info_json_resolves_mock_favorite_collection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_favorite_collection(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("fav456")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "favorite");
    assert_eq!(json["collection"]["collection"]["title"], "Favorite");
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Saved video"
    );
    Ok(())
}

#[test]
fn info_json_resolves_mock_history_collection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_history_collection(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("history")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "history");
    assert_eq!(json["collection"]["collection"]["title"], "History");
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "History video"
    );
    Ok(())
}

#[test]
fn info_json_resolves_mock_watch_later_collection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone()).save(&Credentials {
        cookie: Some("SESSDATA=WEB_COOKIE".to_owned()),
        access_key: None,
        tv_access_key: None,
    })?;
    mock_watch_later_collection(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("watch-later")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "watch_later");
    assert_eq!(json["collection"]["collection"]["title"], "Watch later");
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Watch later video"
    );
    Ok(())
}

#[test]
fn info_json_resolves_mock_following_collection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone()).save(&Credentials {
        cookie: Some("SESSDATA=WEB_COOKIE".to_owned()),
        access_key: None,
        tv_access_key: None,
    })?;
    mock_following_collection(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("following")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "following");
    assert_eq!(
        json["collection"]["collection"]["title"],
        "Following videos"
    );
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Following video"
    );
    Ok(())
}

#[test]
fn info_json_resolves_mock_recommendation_collection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_recommendation_collection(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("recommendations")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "recommendation");
    assert_eq!(json["collection"]["collection"]["title"], "Recommendations");
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Recommended video"
    );
    Ok(())
}

#[test]
fn info_json_resolves_related_recommendations_with_selection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_related_recommendations(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("related:https://m.bilibili.com/video/av170001")
        .arg("--select")
        .arg("2,1,2")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(
        json["collection"]["collection"]["kind"],
        "related_recommendation"
    );
    assert_eq!(json["collection"]["collection"]["id"], 170_001);
    assert_eq!(
        json["collection"]["collection"]["items"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        json["collection"]["selected_items"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Related second"
    );
    assert_eq!(
        json["collection"]["selected_items"][1]["title"],
        "Related first"
    );
    Ok(())
}

#[test]
fn info_json_related_recommendations_allows_empty_result() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/archive/related")
            .query_param("aid", "170001");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": 0, "data": []}));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("related:170001")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(
        json["collection"]["collection"]["kind"],
        "related_recommendation"
    );
    assert_eq!(
        json["collection"]["collection"]["items"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    assert_eq!(
        json["collection"]["selected_items"]
            .as_array()
            .map(Vec::len),
        Some(0)
    );
    Ok(())
}

#[test]
fn related_recommendation_invalid_input_and_api_failure_are_reported() -> anyhow::Result<()> {
    let invalid = bbdown_command()?
        .arg("info")
        .arg("related:ep123")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    assert!(String::from_utf8(invalid.stderr)?.contains("invalid input"));

    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/archive/related")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -404,
            "message": "related source unavailable"
        }));
    });
    let failed = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("related:170001")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    assert!(String::from_utf8(failed.stderr)?.contains("API returned code -404"));
    Ok(())
}

#[test]
fn plan_related_recommendations_resolves_only_selected_video() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_related_recommendations(&server);
    let unselected_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170002");
        then.status(500);
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170003")
            .query_param("cid", "3003")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{"id": 80, "baseUrl": "https://video.example/80.m4s"}],
                    "audio": []
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170003")
            .query_param("cid", "3003");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg("related:av170001")
        .arg("--select")
        .arg("2")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["entries"][0]["aid"], 170_003);
    assert_eq!(json["entries"][0]["cid"], 3_003);
    unselected_playurl.assert_calls(0);
    Ok(())
}

#[test]
fn download_related_recommendations_downloads_only_selected_video() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_related_recommendations(&server);
    let unselected_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170002");
        then.status(500);
    });
    let selected_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170003")
            .query_param("cid", "3003")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": []
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170003")
            .query_param("cid", "3003");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });
    let selected_media = server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("related video bytes");
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("related:av170001")
        .arg("--select")
        .arg("2")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["entries"][0]["title"], "Related second");
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "related video bytes"
    );
    unselected_playurl.assert_calls(0);
    selected_playurl.assert_calls(1);
    selected_media.assert_calls(1);
    Ok(())
}

#[test]
fn plan_json_resolves_mock_video_streams() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_video_stream_plan_endpoints(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["title"], "Mock video");
    assert_eq!(json["entries"][0]["streams"]["videos"][0]["id"], 80);
    assert_eq!(
        json["entries"][0]["streams"]["audios"][0]["language"],
        "ja-JP"
    );
    assert_eq!(
        json["entries"][0]["streams"]["audios"][0]["language_doc"],
        "Japanese"
    );
    assert_plan_stream_qualities(&json);
    assert_eq!(json["entries"][0]["subtitles"][0]["language"], "ai-en");
    assert_eq!(json["entries"][0]["subtitles"][0]["is_ai_generated"], true);
    assert_eq!(json["entries"][0]["subtitles"][0]["ai_type"], 1);
    assert_eq!(json["entries"][0]["subtitles"][0]["ai_status"], 2);
    assert_eq!(json["entries"][0]["subtitles"][0]["format"], "json");
    assert_eq!(
        json["entries"][0]["danmaku"]["xml_url"],
        "https://comment.bilibili.com/2.xml"
    );
    assert_plan_chapters(&json);

    assert_human_plan_lists_qualities(&credential_file, &server)?;
    Ok(())
}

#[test]
fn plan_credential_preflight_warn_keeps_json_stdout_clean() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_video_stream_plan_endpoints(&server);
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("warn")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("plan")
        .arg("av170001")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stdout_json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(stdout_json["title"], "Mock video");
    assert!(stderr.contains("credential preflight warning"));
    assert!(stderr.contains("cookie for WEB playurl has stale lifecycle metadata"));
    assert!(!String::from_utf8(output.stdout)?.contains("credential preflight"));
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_warns_on_stale_optional_web_cookie() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_video_stream_plan_endpoints(&server);
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("plan")
        .arg("av170001")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stdout_json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(stdout_json["title"], "Mock video");
    assert!(stderr.contains("credential preflight warning"));
    assert!(stderr.contains("cookie for WEB playurl has stale lifecycle metadata"));
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_blocks_missing_cookie_for_history() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-preflight")
        .arg("fail")
        .arg("plan")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(output.stdout.len(), 0);
    assert!(stderr.contains("credential preflight failed"));
    assert!(stderr.contains("authenticated WEB API requires cookie"));
    Ok(())
}

#[test]
fn plan_credential_preflight_renew_marks_web_cookie_checked_when_refresh_not_needed()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_cookie_profile(&credential_file)?;
    mock_history_collection(&server);
    mock_history_stream_plan_endpoints(&server);
    let info_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/cookie/info")
            .query_param("csrf", "OLD_CSRF")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh": false, "timestamp": 1_710_000_000_000_u64}
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-login/web/cookie/refresh");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh_token": "UNUSED"}
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--web-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("plan")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(json["entries"][0]["title"], "History video");
    assert!(!stderr.contains("cookie for authenticated WEB API has stale lifecycle metadata"));
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    let metadata = profiles.profile_metadata("default")?;
    let cookie_metadata = metadata
        .credential(CredentialKind::Cookie)
        .ok_or_else(|| anyhow::anyhow!("missing cookie metadata"))?;
    assert_eq!(cookie_metadata.acquired_at_unix_millis, Some(1_000));
    assert!(cookie_metadata.checked_at_unix_millis.is_some());
    info_mock.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
fn plan_credential_preflight_renew_skips_access_key_refresh_when_required_cookie_is_missing()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "not logged in"
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("plan")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("authenticated WEB API requires cookie"));
    assert!(!stderr.contains("credential preflight: access_key refreshed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    refresh.assert_calls(0);
    history.assert_calls(1);
    Ok(())
}

#[test]
fn plan_credential_preflight_renew_skips_tv_refresh_when_required_cookie_is_missing()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let refresh = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("tv")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("plan")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("authenticated WEB API requires cookie"));
    assert!(!stderr.contains("credential preflight: tv_access_key refreshed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("OLD_TV_ACCESS")
    );
    refresh.assert_calls(0);
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_allows_public_space_dynamic_without_cookie() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_space_dynamic_collection(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "9988")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://video.example/space-dynamic.m4s",
                        "base_url": "https://video.example/space-dynamic.m4s"
                    }],
                    "audio": []
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "9988");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("plan")
        .arg("https://space.bilibili.com/123/dynamic")
        .arg("--select")
        .arg("latest")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(json["entries"][0]["title"], "Space dynamic video");
    assert!(!stderr.contains("credential preflight failed"));
    assert!(!stderr.contains("authenticated WEB API requires cookie"));
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_blocks_stale_intl_access_key() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_access_key("INTL_ACCESS_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("plan")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(output.stdout.len(), 0);
    assert!(stderr.contains("credential preflight failed"));
    assert!(stderr.contains("access_key for intl playurl has stale lifecycle metadata"));
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn plan_credential_preflight_fail_allows_missing_restricted_access_key() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param_missing("access_key")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": "https://proxy.example/video.m4s",
                    "base_url": "https://proxy.example/video.m4s"
                }],
                "audio": []
            }
        }));
    });
    mock_empty_player_v2(&server, "10", "100");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("plan")
        .arg("ep1000")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(json["entries"][0]["source"], "pgc_proxy");
    assert!(!stderr.contains("credential preflight failed"));
    assert!(!stderr.contains("restricted-area proxy requires access_key"));
    proxy_mock.assert_calls(1);
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_allows_pgc_tv_with_restricted_proxy_configured()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_tv_access_key("TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_checked_at_unix_millis(9_000_000_000_000),
    );
    profiles.set_profile_metadata("default", metadata)?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "TV Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    let tv_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/api/playurltv")
            .query_param("ep_id", "1000")
            .query_param("access_key", "TV_ACCESS")
            .query_param("appkey", "4409e2ce8ffd12b8")
            .query_param("cid", "100")
            .query_param("object_id", "10")
            .query_param_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://tv.example/video.m4s",
                        "base_url": "https://tv.example/video.m4s"
                    }],
                    "audio": []
                }
            }
        }));
    });
    mock_empty_player_v2(&server, "10", "100");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--tv-api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--playurl-mode")
        .arg("tv")
        .arg("--restricted-area-proxy")
        .arg("hk=https://proxy.example/playurl")
        .arg("plan")
        .arg("ep1000")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;

    tv_playurl.assert();
    assert_eq!(json["entries"][0]["source"], "pgc_tv");
    Ok(())
}

#[test]
fn plan_credential_preflight_fail_allows_public_video_with_restricted_proxy_configured()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_video_stream_plan_endpoints(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--restricted-area-proxy")
        .arg("hk=https://proxy.example/playurl")
        .arg("plan")
        .arg("av170001")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stdout_json: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(stdout_json["title"], "Mock video");
    assert!(!stderr.contains("restricted-area proxy requires access_key"));
    Ok(())
}

#[test]
fn plan_search_with_proxy_fails_preflight_for_expired_generic_access_key() -> anyhow::Result<()> {
    let api_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_search_proxy_access_key_profile(
        &credential_file,
        SEARCH_PGC_EXPIRED_ACCESS_KEY,
        SEARCH_PGC_OLD_REFRESH_TOKEN,
    )?;
    let nav = mock_search_nav(&api_server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(api_server.base_url())
        .arg("--pgc-base")
        .arg(api_server.base_url())
        .arg("--passport-base")
        .arg(api_server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", api_server.base_url()))
        .arg("plan")
        .arg("search:Rust")
        .arg("--select")
        .arg("1")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(output.stdout.len(), 0);
    assert!(stderr.contains("credential preflight failed"));
    assert!(stderr.contains("expired"));
    nav.assert_calls(0);
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some(SEARCH_PGC_EXPIRED_ACCESS_KEY)
    );
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn plan_search_with_proxy_renews_generic_access_key_before_pgc_fallback() -> anyhow::Result<()> {
    let api_server = MockServer::start();
    let pgc_server = MockServer::start();
    let proxy_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_search_proxy_access_key_profile(
        &credential_file,
        SEARCH_PGC_EXPIRED_ACCESS_KEY,
        SEARCH_PGC_OLD_REFRESH_TOKEN,
    )?;

    let refresh = api_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", SEARCH_PGC_EXPIRED_ACCESS_KEY)
            .form_urlencoded_tuple("refresh_token", SEARCH_PGC_OLD_REFRESH_TOKEN)
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": SEARCH_PGC_RENEWED_ACCESS_KEY,
                    "refresh_token": SEARCH_PGC_NEW_REFRESH_TOKEN,
                    "expires_in": 60
                }
            }
        }));
    });
    mock_search_nav(&api_server);
    let search = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/search/type")
            .query_param("keyword", "Rust")
            .query_param("page", "1")
            .query_param("order", "totalrank")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "numResults": 1,
                "numPages": 1,
                "pagesize": 1,
                "result": [{
                    "type": "video",
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "title": "Selected PGC episode"
                }]
            }
        }));
    });
    let selected_view = api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("bvid", "BV1Q541167Qg");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 455_017_605,
                "bvid": "BV1Q541167Qg",
                "title": "Selected PGC episode",
                "redirect_url": "https://www.bilibili.com/bangumi/play/ep1000"
            }
        }));
    });
    let season = pgc_server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Selected PGC season",
                "episodes": [{
                    "aid": 455_017_605,
                    "bvid": "BV1Q541167Qg",
                    "cid": 11,
                    "id": 1000,
                    "ep_id": 1000,
                    "title": "1",
                    "long_title": "Selected episode"
                }]
            }
        }));
    });
    let official_pgc = pgc_server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000")
            .query_param("avid", "455017605")
            .query_param("cid", "11")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy = proxy_server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("avid", "455017605")
            .query_param("cid", "11")
            .query_param("area", "hk")
            .query_param("access_key", SEARCH_PGC_RENEWED_ACCESS_KEY)
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": "https://proxy.example/selected-video.m4s",
                    "base_url": "https://proxy.example/selected-video.m4s"
                }],
                "audio": []
            }
        }));
    });
    mock_empty_player_v2(&api_server, "455017605", "11");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(api_server.base_url())
        .arg("--pgc-base")
        .arg(pgc_server.base_url())
        .arg("--passport-base")
        .arg(api_server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", proxy_server.base_url()))
        .arg("plan")
        .arg("search:Rust")
        .arg("--select")
        .arg("1")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let plan: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(plan["entries"][0]["source"], "pgc_proxy");
    assert!(stderr.contains("credential preflight: access_key refreshed"));
    for secret in [
        SEARCH_PGC_EXPIRED_ACCESS_KEY,
        SEARCH_PGC_OLD_REFRESH_TOKEN,
        SEARCH_PGC_RENEWED_ACCESS_KEY,
        SEARCH_PGC_NEW_REFRESH_TOKEN,
    ] {
        assert!(!stderr.contains(secret));
    }
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some(SEARCH_PGC_RENEWED_ACCESS_KEY)
    );
    refresh.assert_calls(1);
    search.assert_calls(1);
    selected_view.assert_calls(1);
    season.assert_calls(1);
    official_pgc.assert_calls(1);
    proxy.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn plan_credential_preflight_renew_refreshes_restricted_access_key() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param("access_key", "AUTO_ACCESS_SECRET")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": "https://proxy.example/video.m4s",
                    "base_url": "https://proxy.example/video.m4s"
                }],
                "audio": []
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "10")
            .query_param("cid", "100");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("plan")
        .arg("ep1000")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let plan: Value = serde_json::from_slice(&output.stdout)?;
    let stderr = String::from_utf8(output.stderr)?;

    assert_eq!(plan["entries"][0]["source"], "pgc_proxy");
    assert!(stderr.contains("credential preflight: access_key refreshed"));
    for secret in ["ACCESS_SECRET", "OLD_REFRESH_SECRET", "AUTO_ACCESS_SECRET"] {
        assert!(!stderr.contains(secret));
    }
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    refresh_mock.assert_calls(1);
    proxy_mock.assert_calls(1);
    Ok(())
}

fn mock_video_stream_plan_endpoints(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": []
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "accept_quality": [80, 64],
                "accept_description": ["1080P", "720P"],
                "support_formats": [
                    {"quality": 80, "new_description": "1080P 高码率"},
                    {"quality": 64, "display_desc": "720P"}
                ],
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://video.example/80.m4s",
                        "base_url": "https://video.example/80.m4s"
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": "https://audio.example/30280.m4s",
                        "base_url": "https://audio.example/30280.m4s",
                        "language": "ja-JP",
                        "language_doc": "Japanese"
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "subtitle": {"subtitles": [{
                    "lan": "ai-en",
                    "lan_doc": "English (AI)",
                    "subtitle_url": "https://aisubtitle.hdslb.com/bfs/ai_subtitle/opaque-ai-object",
                    "ai_type": 1,
                    "ai_status": 2
                }]},
                "view_points": [
                    {"content": "Opening", "from": 0, "to": 15},
                    {"content": "Main", "from": 15, "to": 180}
                ]
            }
        }));
    });
}

fn mock_history_stream_plan_endpoints(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "9988")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://video.example/history-80.m4s",
                        "base_url": "https://video.example/history-80.m4s"
                    }],
                    "audio": []
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "9988");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });
}

fn assert_plan_chapters(json: &Value) {
    assert_eq!(
        json["entries"][0]["chapters"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(json["entries"][0]["chapters"][0]["title"], "Opening");
    assert_eq!(json["entries"][0]["chapters"][0]["start_seconds"], 0);
    assert_eq!(json["entries"][0]["chapters"][0]["end_seconds"], 15);
}

#[test]
fn playback_json_resolves_media_request_specs() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_playback_metadata(&server);
    mock_playback_streams(&server);
    let subtitle_mock = mock_empty_player_v2(&server, "170001", "2");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("playback")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["title"], "Mock video");
    assert_eq!(json["entries"][0]["qualities"][0]["id"], 80);
    assert_eq!(json["entries"][0]["duration_seconds"], 90);
    assert_eq!(
        json["entries"][0]["variants"].as_array().map(Vec::len),
        Some(3)
    );
    assert_playback_abr_metadata(&json)?;
    let variant = &json["entries"][0]["variants"][0];
    assert_eq!(variant["kind"], "dash");
    assert_eq!(variant["bandwidth"], 1_328_000);
    assert_eq!(
        variant["codecs"],
        serde_json::json!(["avc1.640028", "mp4a.40.2"])
    );
    assert_eq!(
        variant["mime_types"],
        serde_json::json!(["video/mp4", "audio/mp4"])
    );
    assert_eq!(variant["width"], 1920);
    assert_eq!(variant["height"], 1080);
    assert_playback_selection_hints(&json);
    assert_eq!(
        variant["video"]["url"],
        "https://video.example/80.m4s?token=secret"
    );
    assert_eq!(
        variant["video"]["backup_urls"],
        serde_json::json!(["https://backup.example/80.m4s"])
    );
    assert_eq!(variant["video"]["headers"][0]["name"], "referer");
    assert_eq!(
        variant["video"]["headers"][0]["value"],
        "https://www.bilibili.com/"
    );
    assert_eq!(variant["video"]["headers"][1]["name"], "user-agent");
    assert_eq!(
        variant["video"]["cache_key"]["content_id"],
        "BV1xx411c7mD-cid2"
    );
    assert_eq!(variant["video"]["cache_key"]["media_kind"], "video");
    assert_eq!(variant["video"]["cache_key"]["stream_id"], 80);
    assert_eq!(
        variant["video"]["cache_key"]["source_hash"]
            .as_str()
            .map(str::len),
        Some(32)
    );
    assert_eq!(
        variant["audio"]["url"],
        "https://audio.example/30280.m4s?token=secret"
    );
    assert_eq!(variant["audio"]["language"], "ja-JP");
    assert_eq!(variant["audio"]["language_doc"], "Japanese");
    assert_eq!(variant["audio"]["cache_key"]["media_kind"], "audio");

    let mut human = bbdown_command()?;
    human
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("playback")
        .arg("av170001");
    let text = String::from_utf8(human.assert().success().get_output().stdout.clone())?;
    assert!(text.contains("variants: 3"));
    assert!(text.contains("kind=dash"));
    assert!(text.contains("abr=1/1 switchable=false"));
    assert!(text.contains("audio_lang=ja-JP"));
    assert!(text.contains("format=h264+aac"));
    assert!(text.contains("avc1.640028+mp4a.40.2"));
    assert!(text.contains("avplayer=preferred"));
    subtitle_mock.assert_calls(0);
    Ok(())
}

#[test]
fn playback_json_uses_tv_playurl_mode() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone())
        .save(&Credentials::default().with_tv_access_key("TV_ACCESS"))?;
    mock_playback_metadata(&server);
    let tv_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/tv/playurl")
            .query_param("access_key", "TV_ACCESS")
            .query_param("appkey", "4409e2ce8ffd12b8")
            .query_param("cid", "2")
            .query_param("mobi_app", "android_tv_yst")
            .query_param("object_id", "170001")
            .query_param("platform", "android")
            .query_param("playurl_type", "1")
            .query_param_exists("ts")
            .query_param_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "base_url": "https://tv.example/video.m4s",
                        "codecs": "avc1.640028",
                        "bandwidth": 1_000_000,
                        "mime_type": "video/mp4"
                    }],
                    "audio": []
                }
            }
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--tv-api-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("tv")
        .arg("playback")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    tv_playurl.assert();
    assert_eq!(json["entries"][0]["source"], "normal_tv");
    assert_eq!(
        json["entries"][0]["variants"][0]["video"]["url"],
        "https://tv.example/video.m4s"
    );
    Ok(())
}

#[test]
fn playback_json_uses_app_playurl_mode() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone())
        .save(&Credentials::default().with_access_key("APP_ACCESS"))?;
    mock_playback_metadata(&server);
    let app_response = app_play_view_response_frame("https://app.example/video.m4s")?;
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 APP_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("playback")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    app_playurl.assert();
    assert_eq!(json["entries"][0]["source"], "normal_app");
    assert_eq!(
        json["entries"][0]["variants"][0]["video"]["url"],
        "https://app.example/video.m4s"
    );
    assert_eq!(
        json["entries"][0]["variants"][0]["selection_hints"]["avplayer"]["video_codec_family"],
        "hevc"
    );
    assert_eq!(json["entries"][0]["variants"][0]["width"], 1920);
    assert_eq!(json["entries"][0]["variants"][0]["height"], 1080);
    assert_eq!(json["entries"][0]["variants"][0]["frame_rate"], "60");
    Ok(())
}

#[test]
fn playback_app_uses_tv_access_key_when_generic_key_is_intl_provider() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default()
            .with_access_key("INTL_ACCESS")
            .with_tv_access_key("TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BiliIntlOauth2),
    );
    profiles.set_profile_metadata("default", metadata)?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;
    mock_playback_metadata(&server);
    let app_response = app_play_view_response_frame("https://app.example/video.m4s")?;
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("playback")
        .arg("av170001")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    app_playurl.assert();
    assert_eq!(json["entries"][0]["source"], "normal_app");
    Ok(())
}

#[test]
fn auth_preflight_renews_tv_access_key_for_app_playback() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    mock_playback_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_response = app_play_view_response_frame("https://app.example/video.m4s")?;
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 NEW_TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("playback")
        .arg("av170001")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;
    let json: Value = serde_json::from_slice(&output.stdout)?;

    assert!(stderr.contains("credential preflight: tv_access_key refreshed"));
    assert_eq!(json["entries"][0]["source"], "normal_app");
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("NEW_TV_ACCESS")
    );
    refresh_mock.assert_calls(1);
    app_playurl.assert_calls(1);
    Ok(())
}

#[test]
fn download_archive_does_not_refresh_tv_key_for_metadata_http_status() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_fresh_refreshable_tv_access_key_profile(&credential_file)?;
    let metadata = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(403).body("forbidden metadata");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("403 Forbidden"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("OLD_TV_ACCESS")
    );
    metadata.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
fn download_archive_does_not_refresh_tv_key_for_tv_mode_metadata_http_status() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_fresh_refreshable_tv_access_key_profile(&credential_file)?;
    let metadata = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(403).body("forbidden metadata");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--tv-api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("tv")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("403 Forbidden"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("OLD_TV_ACCESS")
    );
    metadata.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_tv_key_after_tv_playurl_login_failure() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_fresh_refreshable_tv_access_key_profile(&credential_file)?;
    mock_playback_metadata(&server);
    let stale_tv_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/tv/playurl")
            .query_param("access_key", "OLD_TV_ACCESS")
            .query_param("appkey", "4409e2ce8ffd12b8")
            .query_param("cid", "2")
            .query_param("mobi_app", "android_tv_yst")
            .query_param("object_id", "170001")
            .query_param("platform", "android")
            .query_param("playurl_type", "1")
            .query_param_exists("ts")
            .query_param_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "账号未登录"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });
    let fresh_tv_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/x/tv/playurl")
            .query_param("access_key", "NEW_TV_ACCESS")
            .query_param("appkey", "4409e2ce8ffd12b8")
            .query_param("cid", "2")
            .query_param("mobi_app", "android_tv_yst")
            .query_param("object_id", "170001")
            .query_param("platform", "android")
            .query_param("playurl_type", "1")
            .query_param_exists("ts")
            .query_param_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": []
                }
            }
        }));
    });
    mock_empty_player_v2(&server, "170001", "2");
    let video = server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--tv-api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("tv")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("credential preflight: tv_access_key refreshed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("NEW_TV_ACCESS")
    );
    stale_tv_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    fresh_tv_playurl.assert_calls(1);
    video.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_tv_key_after_app_playurl_http_auth_failure() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_fresh_refreshable_tv_access_key_profile(&credential_file)?;
    mock_playback_metadata(&server);
    let stale_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 OLD_TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(403).body("forbidden token expired");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_response = app_play_view_response_frame(&format!("{}/video.m4s", server.base_url()))?;
    let fresh_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 NEW_TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    let video = server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("credential preflight: tv_access_key refreshed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("NEW_TV_ACCESS")
    );
    stale_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    fresh_app_playurl.assert_calls(1);
    video.assert_calls(1);
    Ok(())
}

fn assert_playback_abr_metadata(json: &Value) -> anyhow::Result<()> {
    assert_eq!(
        json["entries"][0]["cache_key"]["content_id"],
        "BV1xx411c7mD-cid2"
    );
    let groups = json["entries"][0]["abr"]["groups"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("ABR groups should be an array"))?;
    let variant = &json["entries"][0]["variants"][0];
    assert_eq!(groups.len(), 3);
    let group_id = variant["abr"]["group_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("variant ABR group id should be a string"))?;
    let abr_group = groups
        .iter()
        .find(|group| group["id"].as_str() == Some(group_id))
        .ok_or_else(|| anyhow::anyhow!("variant ABR group should exist"))?;
    assert_eq!(abr_group["kind"], "dash_video");
    assert_eq!(abr_group["level_count"], 1);
    assert_eq!(abr_group["min_bandwidth"], 1_328_000);
    assert_eq!(abr_group["max_bandwidth"], 1_328_000);
    assert_eq!(abr_group["variant_ids"], serde_json::json!([variant["id"]]));
    assert_eq!(variant["cache_key"]["variant_kind"], "dash");
    assert_eq!(variant["cache_key"]["variant_id"], variant["id"]);
    assert_eq!(
        variant["cache_key"]["media_keys"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(variant["abr"]["group_id"], abr_group["id"]);
    assert_eq!(variant["abr"]["level_index"], 0);
    assert_eq!(variant["abr"]["level_count"], 1);
    assert_eq!(variant["abr"]["switchable"], false);
    Ok(())
}

fn app_play_view_response_frame(video_url: &str) -> anyhow::Result<Vec<u8>> {
    let reply = TestAppPlayViewReply {
        video_info: Some(TestAppVideoInfo {
            timelength: Some(3_000),
            stream_list: vec![TestAppStreamItem {
                stream_info: Some(TestAppStreamInfo {
                    quality: Some(80),
                    description: Some("1080P".to_owned()),
                }),
                dash_video: Some(TestAppDashVideo {
                    base_url: Some(video_url.to_owned()),
                    backup_url: Vec::new(),
                    bandwidth: Some(1_000_000),
                    codecid: Some(12),
                    size: Some(1000),
                    frame_rate: Some("60".to_owned()),
                    width: Some(1920),
                    height: Some(1080),
                }),
            }],
            dash_audio: vec![TestAppDashItem {
                id: Some(30280),
                base_url: Some("https://app.example/audio.m4s".to_owned()),
                backup_url: Vec::new(),
                bandwidth: Some(128_000),
                size: Some(300),
            }],
        }),
    };
    let payload = reply.encode_to_vec();
    let len = u32::try_from(payload.len())?;
    let mut frame = Vec::with_capacity(payload.len() + 5);
    frame.push(0);
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppPlayViewReply {
    #[prost(message, optional, tag = "1")]
    video_info: Option<TestAppVideoInfo>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppVideoInfo {
    #[prost(uint64, optional, tag = "3")]
    timelength: Option<u64>,
    #[prost(message, repeated, tag = "5")]
    stream_list: Vec<TestAppStreamItem>,
    #[prost(message, repeated, tag = "6")]
    dash_audio: Vec<TestAppDashItem>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppStreamItem {
    #[prost(message, optional, tag = "1")]
    stream_info: Option<TestAppStreamInfo>,
    #[prost(message, optional, tag = "2")]
    dash_video: Option<TestAppDashVideo>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppStreamInfo {
    #[prost(uint32, optional, tag = "1")]
    quality: Option<u32>,
    #[prost(string, optional, tag = "3")]
    description: Option<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppDashVideo {
    #[prost(string, optional, tag = "1")]
    base_url: Option<String>,
    #[prost(string, repeated, tag = "2")]
    backup_url: Vec<String>,
    #[prost(uint32, optional, tag = "3")]
    bandwidth: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    codecid: Option<u32>,
    #[prost(uint64, optional, tag = "6")]
    size: Option<u64>,
    #[prost(string, optional, tag = "9")]
    frame_rate: Option<String>,
    #[prost(int32, optional, tag = "10")]
    width: Option<i32>,
    #[prost(int32, optional, tag = "11")]
    height: Option<i32>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct TestAppDashItem {
    #[prost(uint32, optional, tag = "1")]
    id: Option<u32>,
    #[prost(string, optional, tag = "2")]
    base_url: Option<String>,
    #[prost(string, repeated, tag = "3")]
    backup_url: Vec<String>,
    #[prost(uint32, optional, tag = "4")]
    bandwidth: Option<u32>,
    #[prost(uint64, optional, tag = "7")]
    size: Option<u64>,
}

fn assert_playback_selection_hints(json: &Value) {
    let variant = &json["entries"][0]["variants"][0];
    let hint = &variant["selection_hints"]["avplayer"];
    assert_eq!(hint["format_key"], "h264+aac");
    assert_eq!(hint["video_codec"], "avc1.640028");
    assert_eq!(hint["audio_codec"], "mp4a.40.2");
    assert_eq!(hint["playable"], true);
    assert_eq!(hint["preferred"], true);
    assert_eq!(hint["video_codec_family"], "h264");
    assert_eq!(hint["audio_codec_family"], "aac");
    assert_eq!(
        hint["reasons"],
        serde_json::json!(["dash_container", "h264_video", "aac_audio"])
    );
    let hevc_variant = &json["entries"][0]["variants"][1];
    let hevc_hint = &hevc_variant["selection_hints"]["avplayer"];
    assert_eq!(hevc_hint["format_key"], "hevc+aac");
    assert_eq!(hevc_hint["video_codec"], "hev1.1.6.L120.90");
    assert_eq!(hevc_hint["playable"], true);
    assert_eq!(hevc_hint["video_codec_family"], "hevc");
    assert_eq!(hevc_hint["reasons"][1], "hevc_video");

    let av1_variant = &json["entries"][0]["variants"][2];
    let av1_hint = &av1_variant["selection_hints"]["avplayer"];
    assert_eq!(av1_hint["format_key"], "av1+aac");
    assert_eq!(av1_hint["video_codec"], "av01.0.08M.08");
    assert_eq!(av1_hint["playable"], true);
    assert_eq!(av1_hint["video_codec_family"], "av1");
    assert_eq!(av1_hint["reasons"][1], "av1_video");
}

fn mock_playback_metadata(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": []
        }));
    });
}

fn mock_playback_streams(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "accept_quality": [80, 64],
                "support_formats": [
                    {"quality": 80, "new_description": "1080P 高码率"},
                    {"quality": 64, "display_desc": "720P"}
                ],
                "dash": {
                    "duration": 90,
                    "video": [
                        {
                            "id": 80,
                            "baseUrl": "https://video.example/80.m4s?token=secret",
                            "backupUrl": ["https://backup.example/80.m4s"],
                            "codecs": "avc1.640028",
                            "bandwidth": 1_200_000,
                            "width": 1920,
                            "height": 1080,
                            "frameRate": "60",
                            "mimeType": "video/mp4",
                            "size": 10000
                        },
                        {
                            "id": 64,
                            "baseUrl": "https://video.example/64.m4s?token=secret",
                            "codecs": "hev1.1.6.L120.90",
                            "bandwidth": 800_000,
                            "width": 1280,
                            "height": 720,
                            "frameRate": "30",
                            "mimeType": "video/mp4",
                            "size": 8000
                        },
                        {
                            "id": 120,
                            "baseUrl": "https://video.example/120.m4s?token=secret",
                            "codecs": "av01.0.08M.08",
                            "bandwidth": 600_000,
                            "width": 1280,
                            "height": 720,
                            "frameRate": "30",
                            "mimeType": "video/mp4",
                            "size": 6000
                        }
                    ],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": "https://audio.example/30280.m4s?token=secret",
                        "backupUrl": ["https://backup.example/30280.m4s"],
                        "codecs": "mp4a.40.2",
                        "bandwidth": 128_000,
                        "mimeType": "audio/mp4",
                        "size": 2000,
                        "language": "ja-JP",
                        "language_doc": "Japanese"
                    }]
                }
            }
        }));
    });
}

fn mock_empty_player_v2<'a>(
    server: &'a MockServer,
    aid: &'static str,
    cid: &'static str,
) -> httpmock::Mock<'a> {
    server.mock(move |when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", aid)
            .query_param("cid", cid);
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    })
}

#[test]
fn plan_json_applies_index_range_selection() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock multi page video",
                "pages": [
                    {"page": 1, "cid": 11, "part": "P1"},
                    {"page": 2, "cid": 22, "part": "P2"},
                    {"page": 3, "cid": 33, "part": "P3"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": []
        }));
    });
    for (cid, label) in [(22, "p2"), (33, "p3"), (11, "p1")] {
        server.mock(move |when, then| {
            when.method(GET)
                .path("/x/player/playurl")
                .query_param("avid", "170001")
                .query_param("cid", cid.to_string())
                .query_param("try_look", "1");
            then.status(200).json_body_obj(&serde_json::json!({
                "code": 0,
                "data": {
                    "accept_quality": [80],
                    "support_formats": [{"quality": 80, "new_description": "1080P"}],
                    "dash": {
                        "duration": 3,
                        "video": [{
                            "id": 80,
                            "baseUrl": format!("https://video.example/{label}.m4s"),
                            "base_url": format!("https://video.example/{label}.m4s")
                        }],
                        "audio": [{
                            "id": 30280,
                            "baseUrl": format!("https://audio.example/{label}.m4s"),
                            "base_url": format!("https://audio.example/{label}.m4s")
                        }]
                    }
                }
            }));
        });
        server.mock(move |when, then| {
            when.method(GET)
                .path("/x/player/v2")
                .query_param("aid", "170001")
                .query_param("cid", cid.to_string());
            then.status(200).json_body_obj(&serde_json::json!({
                "code": 0,
                "data": {"subtitle": {"subtitles": []}}
            }));
        });
    }

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg("av170001")
        .arg("--select")
        .arg("2-3,1")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(3));
    assert_eq!(json["entries"][0]["title"], "P2");
    assert_eq!(json["entries"][1]["title"], "P3");
    assert_eq!(json["entries"][2]["title"], "P1");
    Ok(())
}

#[test]
fn plan_json_resolves_mock_favorite_collection_streams() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_favorite_collection(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "9988")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "https://video.example/favorite.m4s",
                        "base_url": "https://video.example/favorite.m4s"
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": "https://audio.example/favorite.m4s",
                        "base_url": "https://audio.example/favorite.m4s"
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "9988");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--restricted-area-proxy")
        .arg("hk=https://proxy.example/playurl")
        .arg("plan")
        .arg("fav456")
        .arg("--select")
        .arg("page:1")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["title"], "Favorite");
    assert_eq!(json["entries"][0]["title"], "Saved video");
    assert_eq!(json["entries"][0]["streams"]["videos"][0]["id"], 80);
    Ok(())
}

fn assert_plan_stream_qualities(json: &Value) {
    assert_eq!(json["entries"][0]["streams"]["accept_quality"][0], 80);
    assert_eq!(json["entries"][0]["streams"]["accept_quality"][1], 64);
    assert_eq!(json["entries"][0]["streams"]["qualities"][0]["id"], 80);
    assert_eq!(
        json["entries"][0]["streams"]["qualities"][0]["description"],
        "1080P 高码率"
    );
    assert_eq!(
        json["entries"][0]["streams"]["qualities"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

fn assert_human_plan_lists_qualities(
    credential_file: &std::path::Path,
    server: &MockServer,
) -> anyhow::Result<()> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("plan")
        .arg("av170001");
    let output = command.assert().success().get_output().stdout.clone();
    let text = String::from_utf8(output)?;
    assert!(text.contains("qualities: 80 (1080P 高码率)"));
    assert!(!text.contains("64 (720P)"));
    assert!(text.contains("videos: 1"));
    assert!(text.contains("q=80"));
    assert!(text.contains("lang=ja-JP"));
    assert!(text.contains("lang_doc=Japanese"));
    assert!(text.contains("subtitles: 1"));
    assert!(text.contains("lang=ai-en"));
    assert!(text.contains("lang_doc=English (AI)"));
    assert!(text.contains("ai=true"));
    assert!(text.contains("ai_type=1"));
    assert!(text.contains("ai_status=2"));
    Ok(())
}

fn mock_favorite_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/v3/fav/resource/list")
            .query_param("media_id", "456")
            .query_param("pn", "1")
            .query_param("ps", "20")
            .query_param("type", "0");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "info": {
                    "media_count": 1,
                    "title": "Favorite",
                    "intro": "Favorite intro",
                    "cover": "https://example.invalid/favorite.jpg",
                    "ctime": 1_700_000_000,
                    "upper": {"mid": 1, "name": "Tester"}
                },
                "medias": [{
                    "id": 170_001,
                    "type": 2,
                    "bvid": "BV1xx411c7mD",
                    "title": "Saved video",
                    "intro": "Saved intro",
                    "cover": "https://example.invalid/saved.jpg",
                    "pubtime": 1_700_000_001,
                    "duration": 3,
                    "attr": 0,
                    "page": 1,
                    "upper": {"mid": 1, "name": "Tester"},
                    "ugc": {"first_cid": 9988}
                }]
            }
        }));
    });
}

fn mock_history_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "cursor": {
                    "max": 170_001,
                    "view_at": 1_700_000_000_i64,
                    "business": "archive"
                },
                "list": [{
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "title": "History video",
                    "pic": "https://example.invalid/history.jpg",
                    "duration": 3,
                    "author_mid": 1,
                    "author_name": "Tester",
                    "history": {
                        "oid": 170_001,
                        "cid": 9988,
                        "page": 1,
                        "business": "archive"
                    }
                }]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "170001")
            .query_param("view_at", "1700000000")
            .query_param("business", "archive")
            .query_param("type", "archive")
            .query_param("ps", "20");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "cursor": {
                    "max": 170_001,
                    "view_at": 1_700_000_000_i64,
                    "business": "archive"
                },
                "list": []
            }
        }));
    });
}

fn mock_watch_later_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/v2/history/toview")
            .header("cookie", "SESSDATA=WEB_COOKIE");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "count": 1,
                "list": [{
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "cid": 0,
                    "title": "Watch later video",
                    "pic": "https://example.invalid/watch-later.jpg",
                    "page": {
                        "cid": 9988,
                        "page": 1,
                        "part": "Watch later video",
                        "duration": 3
                    },
                    "owner": {"mid": 1, "name": "Tester"}
                }]
            }
        }));
    });
}

fn mock_following_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/polymer/web-dynamic/v1/feed/all")
            .query_param("type", "video")
            .query_param("platform", "web")
            .header("cookie", "SESSDATA=WEB_COOKIE");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_more": false,
                "offset": "offset-1",
                "items": [{
                    "type": "DYNAMIC_TYPE_AV",
                    "visible": true,
                    "modules": {
                        "module_author": {
                            "mid": 1,
                            "name": "Tester",
                            "pub_ts": 1_700_000_001_i64
                        },
                        "module_dynamic": {
                            "major": {
                                "type": "MAJOR_TYPE_ARCHIVE",
                                "archive": {
                                    "aid": "170001",
                                    "bvid": "BV1xx411c7mD",
                                    "cover": "https://example.invalid/following.jpg"
                                }
                            }
                        }
                    }
                }]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Following video",
                "desc": "Following description",
                "owner": {"mid": 1, "name": "Tester"},
                "pages": [{"page": 1, "cid": 9988, "part": "Main", "duration": 3}]
            }
        }));
    });
}

fn mock_space_dynamic_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/polymer/web-dynamic/v1/feed/space")
            .query_param("host_mid", "123")
            .query_param("platform", "web")
            .query_param_exists("wts")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "has_more": false,
                "offset": "offset-1",
                "items": [{
                    "type": "DYNAMIC_TYPE_AV",
                    "visible": true,
                    "modules": {
                        "module_author": {
                            "mid": 123,
                            "name": "Uploader",
                            "pub_ts": 1_700_000_001_i64
                        },
                        "module_dynamic": {
                            "major": {
                                "type": "MAJOR_TYPE_ARCHIVE",
                                "archive": {
                                    "aid": "170001",
                                    "bvid": "BV1xx411c7mD",
                                    "cover": "https://example.invalid/space-dynamic.jpg"
                                }
                            }
                        }
                    }
                }]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Space dynamic video",
                "desc": "Space dynamic description",
                "owner": {"mid": 123, "name": "Uploader"},
                "pages": [{"page": 1, "cid": 9988, "part": "Main", "duration": 3}]
            }
        }));
    });
}

fn mock_recommendation_collection(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET).path("/x/web-interface/nav");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/wbi/index/top/feed/rcmd")
            .query_param("ps", "20")
            .query_param("fresh_idx", "1")
            .query_param_exists("wts")
            .query_param_exists("w_rid");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "item": [{
                    "goto": "av",
                    "id": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "cid": 9_988,
                    "pic": "https://example.invalid/recommendation.jpg",
                    "title": "Recommended video",
                    "duration": 3,
                    "owner": {"mid": 1, "name": "Tester"}
                }, {
                    "goto": "live",
                    "id": 170_002,
                    "title": "Skipped live recommendation"
                }]
            }
        }));
    });
}

fn mock_related_recommendations(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/archive/related")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": [
                {
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "cid": 9_988,
                    "title": "Source video",
                    "duration": 3
                },
                {
                    "aid": 170_002,
                    "bvid": "BV1xx411c7mE",
                    "cid": 3_002,
                    "title": "Related first",
                    "duration": 3
                },
                {
                    "aid": 170_003,
                    "bvid": "BV1xx411c7mF",
                    "cid": 3_003,
                    "title": "Related second",
                    "duration": 3
                },
                {
                    "aid": 170_003,
                    "bvid": "BV1xx411c7mF",
                    "cid": 3_003,
                    "title": "Duplicate related video",
                    "duration": 3
                },
                {
                    "aid": 170_004,
                    "bvid": "BV1xx411c7mG",
                    "cid": 3_004,
                    "title": "OGV recommendation",
                    "duration": 3,
                    "is_ogv": true
                },
                {
                    "aid": 170_005,
                    "bvid": "BV1xx411c7mH",
                    "cid": 0,
                    "title": "Missing cid"
                }
            ]
        }));
    });
}

#[test]
#[allow(clippy::too_many_lines)]
fn plan_json_uses_restricted_area_proxy_after_official_pgc_failure() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone()).save(&Credentials {
        cookie: Some("SESSDATA=COOKIE_SECRET".to_owned()),
        access_key: Some("ACCESS_SECRET".to_owned()),
        tv_access_key: None,
    })?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("proxy_token", "a=b")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param("access_key", "ACCESS_SECRET")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P 高码率"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": "https://proxy.example/video.m4s",
                    "base_url": "https://proxy.example/video.m4s"
                }],
                "audio": []
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "10")
            .query_param("cid", "100");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!(
            "hk={}/proxy-playurl?proxy_token=a%3Db",
            server.base_url()
        ))
        .arg("plan")
        .arg("ep1000")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(json["entries"][0]["source"], "pgc_proxy");
    assert_eq!(json["entries"][0]["streams"]["videos"][0]["id"], 80);
    assert_eq!(json["entries"][0]["streams"]["qualities"][0]["id"], 80);
    assert_eq!(
        json["entries"][0]["streams"]["qualities"][0]["description"],
        "1080P 高码率"
    );
    assert_eq!(
        json["entries"][0]["diagnostics"]["attempts"][0]["source"],
        "pgc_web"
    );
    assert_eq!(
        json["entries"][0]["diagnostics"]["attempts"][1]["area"],
        "hk"
    );
    let output_text = String::from_utf8(output)?;
    assert!(!output_text.contains("ACCESS_SECRET"));
    assert!(!output_text.contains("COOKIE_SECRET"));
    assert!(!output_text.contains("access_key"));
    assert!(!output_text.contains("proxy_token"));
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_restricted_pgc_uses_signed_urls_and_mocked_cdn_shards() -> anyhow::Result<()> {
    let api = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let media_bytes: Vec<u8> = (0_u8..=250)
        .cycle()
        .take(2 * 1024 * 1024 + 512 * 1024)
        .collect();
    let origin = RangeMediaServer::start(media_bytes.clone())?;
    let cdn_a = RangeMediaServer::start(media_bytes.clone())?;
    let cdn_b = RangeMediaServer::start(media_bytes.clone())?;
    let media_url = format!(
        "http://{}/signed/video.m4s?deadline=123&asset=media",
        origin.host
    );

    api.mock(|when, then| {
        when.method(GET).path("/pgc/view/web/season").query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Mock Restricted Season",
                "episodes": [{"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}]
            }
        }));
    });
    let official = api.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": -40301, "message": "area restricted"}));
    });
    let proxy = api.mock(|when, then| {
        when.method(GET)
            .path("/base/pgc/player/web/playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "dash": {"duration": 3, "video": [{"id": 80, "baseUrl": media_url, "base_url": media_url}], "audio": []}
        }));
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(api.base_url())
        .arg("--pgc-base")
        .arg(api.base_url())
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-api-proxy")
        .arg(format!("hk={}/base?route=pgc", api.base_url()))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--cdn-host")
        .arg(&cdn_a.host)
        .arg("--cdn-host")
        .arg(&cdn_b.host)
        .arg("--cdn-parallel")
        .arg("2")
        .arg("--json")
        .arg("--progress-json");
    let output = command.output()?;
    if !output.status.success() {
        let range_summaries = [&origin, &cdn_a, &cdn_b].map(|server| {
            server
                .request_snapshot()
                .iter()
                .flat_map(|request| request.lines())
                .filter(|line| line.to_ascii_lowercase().starts_with("range:"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        });
        anyhow::bail!(
            "mock download failed with subprocess status {:?}; range requests by host: {range_summaries:#?}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let report: Value = serde_json::from_slice(&output.stdout)?;
    if let Some(source) = report["entries"][0]["source"].as_str() {
        assert_eq!(source, "pgc_proxy");
    }
    let downloaded = downloaded_file_path(&report, "video")?;
    assert_eq!(fs::read(downloaded)?, media_bytes);

    official.assert_calls(1);
    proxy.assert_calls(1);
    let server_requests = [&origin, &cdn_a, &cdn_b].map(RangeMediaServer::request_snapshot);
    let requests = server_requests
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    let requests_lower = requests
        .iter()
        .map(|request| request.to_ascii_lowercase())
        .collect::<Vec<_>>();
    assert!(
        requests_lower
            .iter()
            .any(|request| request.contains("range: bytes=0-0")),
        "{requests:#?}"
    );
    assert!(
        requests_lower
            .iter()
            .any(|request| request.contains("range: bytes=1-65535")),
        "{requests:#?}"
    );
    assert!(
        requests_lower
            .iter()
            .any(|request| request.contains("deadline=123&asset=media"))
    );
    assert!(
        requests_lower
            .iter()
            .any(|request| request.contains("range: bytes=0-16383")),
        "{requests:#?}"
    );
    let sharding_hosts = server_requests
        .iter()
        .filter(|host_requests| {
            host_requests.iter().any(|request| {
                let request = request.to_ascii_lowercase();
                request.contains("range: bytes=0-1048575")
                    || request.contains("range: bytes=1048576-2097151")
            })
        })
        .count();
    assert!(
        sharding_hosts >= 2,
        "expected shard requests to use two hosts: {server_requests:#?}"
    );
    let events = json_object_lines(&output.stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "file_progress"
            && event["kind"] == "video"
            && event["bytes_written"] == media_bytes.len()
    }));
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "file_completed" && event["kind"] == "video")
    );
    let shard_events = events
        .iter()
        .filter(|event| event["type"] == "cdn_shard_completed" && event["kind"] == "video")
        .collect::<Vec<_>>();
    let shard_bytes = shard_events
        .iter()
        .filter_map(|event| event["bytes"].as_u64())
        .sum::<u64>();
    let mut shard_hosts = shard_events
        .iter()
        .filter_map(|event| event["host"].as_str())
        .collect::<Vec<_>>();
    shard_hosts.sort_unstable();
    shard_hosts.dedup();
    assert_eq!(shard_bytes, media_bytes.len() as u64);
    assert!(
        shard_hosts.len() >= 2,
        "shards should complete on two hosts: {shard_events:#?}"
    );
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_json_writes_mock_media_files() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [
                        {
                            "id": 80,
                            "baseUrl": format!("{}/video.m4s", server.base_url()),
                            "base_url": format!("{}/video.m4s", server.base_url())
                        },
                        {
                            "id": 64,
                            "baseUrl": format!("{}/video-64.m4s", server.base_url()),
                            "base_url": format!("{}/video-64.m4s", server.base_url())
                        }
                    ],
                    "audio": [
                        {
                            "id": 30280,
                            "baseUrl": format!("{}/audio.m4s", server.base_url()),
                            "base_url": format!("{}/audio.m4s", server.base_url()),
                            "language": "ja-JP",
                            "language_doc": "Japanese"
                        },
                        {
                            "id": 30216,
                            "baseUrl": format!("{}/audio-30216.m4s", server.base_url()),
                            "base_url": format!("{}/audio-30216.m4s", server.base_url()),
                            "language": "en-US",
                            "language_doc": "English"
                        }
                    ]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "subtitle": {
                    "subtitles": [{
                        "lan": "en",
                        "lan_doc": "English",
                        "subtitle_url": format!("{}/subtitle.ass", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    server.mock(|when, then| {
        when.method(GET).path("/video-64.m4s");
        then.status(200).body("video64");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio.m4s");
        then.status(200).body("audio");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio-30216.m4s");
        then.status(200).body("audio30216");
    });
    server.mock(|when, then| {
        when.method(GET).path("/subtitle.ass");
        then.status(200).body("[Script Info]");
    });
    server.mock(|when, then| {
        when.method(GET).path("/cover.jpg");
        then.status(200).body("cover");
    });
    server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body("<i/>");
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--video-quality")
        .arg("64")
        .arg("--audio-quality")
        .arg("30216")
        .arg("--audio-language")
        .arg("English")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(5)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "video64"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "audio")?)?,
        "audio30216"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "subtitle")?)?,
        "[Script Info]"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "cover"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "danmaku")?)?,
        "<i/>"
    );
    Ok(())
}

#[test]
fn download_subtitle_ai_policy_only_ai_writes_json_without_media() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let exclude_ai_output_dir = temp.path().join("exclude-ai-downloads");
    let only_ai_output_dir = temp.path().join("only-ai-downloads");
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "subtitle": {
                    "subtitles": [{
                        "lan": "en",
                        "lan_doc": "English",
                        "subtitle_url": format!("{}/subtitle.ass", server.base_url())
                    }, {
                        "lan": "ai-en",
                        "lan_doc": "English (AI)",
                        "subtitle_url": format!("{}/subtitle-ai.json", server.base_url()),
                        "ai_type": 1,
                        "ai_status": 2
                    }]
                }
            }
        }));
    });
    let manual_subtitle = server.mock(|when, then| {
        when.method(GET).path("/subtitle.ass");
        then.status(200).body("manual");
    });
    let ai_json = r#"{"body":[{"from":0,"to":1000,"content":"AI subtitle"}]}"#;
    let ai_subtitle = server.mock(|when, then| {
        when.method(GET).path("/subtitle-ai.json");
        then.status(200).body(ai_json);
    });
    let media = server.mock(|when, then| {
        when.method(GET).path("/x/player/playurl");
        then.status(500);
    });

    let excluded = download_subtitle_policy_json(
        &server,
        &credential_file,
        &exclude_ai_output_dir,
        "exclude-ai",
    )?;
    assert_eq!(manual_subtitle.calls(), 1);
    assert_eq!(ai_subtitle.calls(), 0);
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&excluded, "subtitle")?)?,
        "manual"
    );

    let only_ai =
        download_subtitle_policy_json(&server, &credential_file, &only_ai_output_dir, "only-ai")?;

    assert_eq!(manual_subtitle.calls(), 1);
    assert_eq!(ai_subtitle.calls(), 1);
    assert_eq!(
        only_ai["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&only_ai, "subtitle")?)?,
        ai_json
    );
    assert_eq!(
        Path::new(downloaded_file_path(&only_ai, "subtitle")?).extension(),
        Some(std::ffi::OsStr::new("json"))
    );
    media.assert_calls(0);
    Ok(())
}

fn download_subtitle_policy_json(
    server: &MockServer,
    credential_file: &Path,
    output_dir: &Path,
    policy: &str,
) -> anyhow::Result<Value> {
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(output_dir)
        .arg("--only")
        .arg("subtitle")
        .arg("--subtitle-ai")
        .arg(policy)
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    Ok(serde_json::from_slice(&output)?)
}

#[test]
fn download_progress_json_writes_events_to_stderr() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download(&server);
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("warn")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json")
        .arg("--progress-json");
    let assert = command.assert().success();
    let output = assert.get_output();
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        report["entries"][0]["files"].as_array().map(Vec::len),
        Some(2)
    );
    let events = json_lines(&output.stderr)?;
    assert!(events.iter().any(|event| event["type"] == "plan_started"));
    assert!(events.iter().any(|event| event["type"] == "entry_started"));
    assert!(events.iter().any(|event| {
        event["type"] == "file_progress" && event["kind"] == "video" && event["bytes_written"] == 5
    }));
    assert!(events.iter().any(|event| {
        event["type"] == "file_completed" && event["kind"] == "audio" && event["total_bytes"] == 5
    }));
    let media_host = server_authority(&server)?;
    let video_body_event = events
        .iter()
        .find(|event| {
            event["type"] == "transfer_bytes_received"
                && event["kind"] == "video"
                && event["phase"] == "whole_file"
                && event["bytes_delta"] == 5
        })
        .ok_or_else(|| anyhow::anyhow!("missing video transfer byte event"))?;
    assert_eq!(video_body_event["bytes_received"], 5);
    assert_eq!(video_body_event["host"], media_host);
    assert_eq!(video_body_event["entry_index"], 1);
    let video_request_id = video_body_event["request_id"].clone();
    assert!(events.iter().any(|event| {
        event["type"] == "transfer_diagnostic"
            && event["request_id"] == video_request_id
            && event["phase"] == "whole_file"
            && event["host"] == media_host
            && event["diagnostic"]["event"] == "request_finished"
            && event["diagnostic"]["outcome"]["status"] == "succeeded"
            && event["diagnostic"]["bytes_received"] == 5
    }));
    assert!(events.iter().any(|event| event["type"] == "plan_completed"));

    let human_output_dir = temp.path().join("human-downloads");
    let human_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&human_output_dir)
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let human_stderr = String::from_utf8(human_output.stderr)?;
    assert!(!human_stderr.contains("transfer_bytes_received"));
    assert!(!human_stderr.contains("transfer_diagnostic"));
    Ok(())
}

#[test]
fn download_progress_json_reports_credential_preflight_failure() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_access_key("INTL_ACCESS_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--json")
        .arg("--progress-json")
        .assert()
        .failure()
        .get_output()
        .clone();

    assert_eq!(output.stdout.len(), 0);
    let events = json_object_lines(&output.stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_failed"
            && event["completed_entries"] == 0
            && event["error"].as_str().is_some_and(|error| {
                error.contains("credential preflight failed")
                    && error.contains("access_key for intl playurl has stale lifecycle metadata")
            })
    }));
    Ok(())
}

#[test]
fn download_progress_json_reports_terminal_failure_events() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_video_metadata(&server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": format!("{}/audio.m4s", server.base_url()),
                        "base_url": format!("{}/audio.m4s", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(500).body("fail");
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json")
        .arg("--progress-json")
        .arg("--retry-attempts")
        .arg("1");
    let output = command.assert().failure().get_output().stderr.clone();
    let stderr = String::from_utf8_lossy(&output);
    assert!(stderr.contains("HTTP error"));
    let events = json_object_lines(&output)?;
    assert!(events.iter().any(|event| {
        event["type"] == "file_failed"
            && event["kind"] == "video"
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("HTTP error"))
    }));
    assert!(events.iter().any(|event| {
        event["type"] == "entry_failed"
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("HTTP error"))
    }));
    assert!(events.iter().any(|event| {
        event["type"] == "plan_failed"
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("HTTP error"))
    }));
    assert!(!events.iter().any(|event| event["type"] == "plan_completed"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn download_progress_json_reports_cancelled_on_sigint() -> anyhow::Result<()> {
    let api_server = MockServer::start();
    let media_listener = TcpListener::bind("127.0.0.1:0")?;
    let media_url = format!("http://{}/video.m4s", media_listener.local_addr()?);
    let (media_started_tx, media_started_rx) = mpsc::channel();
    let media_handle = thread::spawn(move || -> anyhow::Result<()> {
        let (mut stream, _) = media_listener.accept()?;
        let mut buffer = [0_u8; 1024];
        let _ = stream.read(&mut buffer)?;
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\n")?;
        let _ = media_started_tx.send(());
        thread::sleep(Duration::from_millis(500));
        let _ = stream.write_all(b"video");
        Ok(())
    });
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_video_metadata(&api_server);
    api_server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": media_url,
                        "base_url": media_url
                    }]
                }
            }
        }));
    });

    let mut command = bbdown_std_command();
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(api_server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--json")
        .arg("--progress-json")
        .arg("--retry-attempts")
        .arg("1");
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn()?;
    media_started_rx.recv_timeout(Duration::from_secs(5))?;
    send_sigint(child.id())?;
    let output = wait_with_output_timeout(child, Duration::from_secs(5))?;
    media_handle
        .join()
        .map_err(|_| anyhow::anyhow!("media server thread panicked"))??;

    assert_eq!(output.status.code(), Some(130));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("download cancelled by Ctrl-C"));
    let events = json_object_lines(&output.stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_cancelled"
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("download cancelled by Ctrl-C"))
    }));
    assert!(!events.iter().any(|event| event["type"] == "plan_completed"));
    Ok(())
}

#[test]
fn download_json_applies_path_templates() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--output-template")
        .arg("{title}-{entry_count:02}")
        .arg("--entry-template")
        .arg("{index:02}-{entry_title}-{aid}-{cid}")
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let output_path = Path::new(
        json["output_dir"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing output_dir"))?,
    );
    let entry_path = Path::new(
        json["entries"][0]["directory"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("missing entry directory"))?,
    );

    assert_eq!(
        output_path.file_name().and_then(std::ffi::OsStr::to_str),
        Some("Mock video-01")
    );
    assert_eq!(
        entry_path.file_name().and_then(std::ffi::OsStr::to_str),
        Some("01-Main-170001-2")
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "video"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "audio")?)?,
        "audio"
    );
    Ok(())
}

#[test]
fn download_no_cover_skips_cover_sidecar() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download_with_cover(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--no-cover")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(2)
    );
    assert!(downloaded_file_path(&json, "cover").is_err());
    Ok(())
}

#[test]
fn download_only_modes_write_selected_file_kind() -> anyhow::Result<()> {
    for (only, kind, expected_body) in [
        ("video", "video", "video"),
        ("audio", "audio", "audio"),
        ("cover", "cover", "cover"),
        ("subtitle", "subtitle", "[Script Info]"),
        ("danmaku", "danmaku", "<i/>"),
    ] {
        let server = MockServer::start();
        let temp = tempfile::tempdir()?;
        let credential_file = temp.path().join("credentials.json");
        let output_dir = temp.path().join("downloads");
        mock_minimal_download_with_sidecars(&server);

        let mut command = bbdown_command()?;
        command
            .arg("--credential-file")
            .arg(&credential_file)
            .arg("--api-base")
            .arg(server.base_url())
            .arg("--comment-base")
            .arg(server.base_url())
            .arg("download")
            .arg("av170001")
            .arg("--output-dir")
            .arg(&output_dir)
            .arg("--only")
            .arg(only)
            .arg("--no-mux")
            .arg("--json");
        let output = command.assert().success().get_output().stdout.clone();
        let json: Value = serde_json::from_slice(&output)?;

        assert_eq!(
            json["entries"][0]["files"].as_array().map(Vec::len),
            Some(1),
            "--only {only} should write one file"
        );
        assert_eq!(
            fs::read_to_string(downloaded_file_path(&json, kind)?)?,
            expected_body,
            "--only {only} should write {kind}"
        );
    }
    Ok(())
}

#[test]
fn download_only_danmaku_can_write_ass_format() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download_with_sidecars(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("danmaku")
        .arg("--danmaku-format")
        .arg("ass")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    let ass_path = downloaded_file_path(&json, "danmaku_ass")?;
    assert!(ass_path.ends_with("danmaku.ass"));
    assert!(fs::read_to_string(ass_path)?.contains("[Script Info]"));
    assert!(downloaded_file_path(&json, "danmaku").is_err());
    Ok(())
}

#[test]
fn download_only_danmaku_can_write_xml_and_ass_formats() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download_with_sidecars(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("danmaku")
        .arg("--danmaku-format")
        .arg("xml,ass")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "danmaku")?)?,
        "<i/>"
    );
    assert!(fs::read_to_string(downloaded_file_path(&json, "danmaku_ass")?)?.contains("[Events]"));
    Ok(())
}

#[test]
fn download_cdn_host_pool_rewrites_media_url_candidates() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download_with_remote_media_host(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("video")
        .arg("--cdn-host")
        .arg(server_authority(&server)?)
        .arg("--cdn-host")
        .arg(server_authority(&server)?)
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "rewritten-video"
    );
    Ok(())
}

#[test]
fn download_cdn_host_conflicts_with_upos_host() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("download")
        .arg("av170001")
        .arg("--upos-host")
        .arg("upos.example")
        .arg("--cdn-host")
        .arg("edge.example");

    command
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
    Ok(())
}

#[test]
fn download_cdn_parallel_rejects_values_outside_supported_range() -> anyhow::Result<()> {
    for parallel in ["1", "9"] {
        let temp = tempfile::tempdir()?;
        let credential_file = temp.path().join("credentials.json");
        let mut command = bbdown_command()?;
        command
            .arg("--credential-file")
            .arg(&credential_file)
            .arg("download")
            .arg("av170001")
            .arg("--cdn-parallel")
            .arg(parallel);
        command.assert().failure().stderr(predicates::str::contains(
            "--cdn-parallel must be between 2 and 8",
        ));
    }
    Ok(())
}

#[test]
fn download_cdn_pool_failure_falls_back_to_origin_and_keeps_sidecars() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_download_with_sidecars(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--cdn-host")
        .arg("127.0.0.1:1")
        .arg("--cdn-probe")
        .arg("--cdn-parallel")
        .arg("2")
        .arg("--no-mux")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(5)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "video"
    );
    assert_ne!(fs::read(downloaded_file_path(&json, "cover")?)?.len(), 0);
    assert_ne!(fs::read(downloaded_file_path(&json, "subtitle")?)?.len(), 0);
    assert_ne!(fs::read(downloaded_file_path(&json, "danmaku")?)?.len(), 0);
    Ok(())
}

#[test]
fn download_upos_host_rejects_path_query_or_fragment() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("download")
        .arg("av170001")
        .arg("--upos-host")
        .arg("upos.example/path");

    command.assert().failure().stderr(predicates::str::contains(
        "--upos-host expects only a host or host:port",
    ));
    Ok(())
}

#[test]
fn download_only_rejects_conflicting_disable_flag() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("download")
        .arg("av170001")
        .arg("--only")
        .arg("cover")
        .arg("--no-cover");

    command.assert().failure().stderr(predicates::str::contains(
        "--only cover conflicts with --no-cover",
    ));
    Ok(())
}

#[test]
fn download_subtitle_ai_policy_requires_subtitles() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("download")
        .arg("av170001")
        .arg("--no-subtitles")
        .arg("--subtitle-ai")
        .arg("exclude-ai");

    command.assert().failure().stderr(predicates::str::contains(
        "--subtitle-ai requires downloadable subtitles",
    ));
    Ok(())
}

#[test]
fn download_only_archive_does_not_duplicate_full_download() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let archive_file = temp.path().join("archive.json");
    let sidecar_output_dir = temp.path().join("sidecar-downloads");
    let full_output_dir = temp.path().join("full-downloads");
    mock_minimal_download_with_sidecars(&server);

    let mut sidecar_command = bbdown_command()?;
    sidecar_command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&sidecar_output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("cover")
        .arg("--json")
        .assert()
        .success();

    let mut full_command = bbdown_command()?;
    full_command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&full_output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--json");
    let output = full_command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(3)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "video")?)?,
        "video"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "audio")?)?,
        "audio"
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "cover"
    );
    Ok(())
}

#[test]
fn download_only_cover_skips_playurl_resolution() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_cover_metadata(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("tv")
        .arg("--credential-preflight")
        .arg("fail")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("cover")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "cover"
    );
    Ok(())
}

#[test]
fn download_only_cover_with_archive_skips_playurl_resolution() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let archive_file = temp.path().join("archive.json");
    let output_dir = temp.path().join("downloads");
    mock_minimal_cover_metadata(&server);

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("cover")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "cover"
    );
    Ok(())
}

#[test]
fn download_only_cover_skips_playurl_credential_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(1),
    );
    profiles.set_profile_metadata("default", metadata)?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;
    mock_minimal_cover_metadata(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("cover")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "cover"
    );
    Ok(())
}

#[test]
fn download_only_cover_skips_intl_access_key_credential_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let cover_url = format!("{}/intl-cover.jpg", server.base_url());
    let season = server.mock(|when, then| {
        when.method(GET)
            .path("/intl/gateway/v2/ogv/view/app/season")
            .query_param("ep_id", "341736")
            .query_param("platform", "android")
            .query_param("s_locale", "zh_SG")
            .query_param("mobi_app", "bstar_a")
            .query_param_missing("access_key");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 34613,
                "title": "Intl Season",
                "cover": cover_url,
                "modules": [{
                    "data": {
                        "episodes": [
                            {"aid": 7, "cid": 70, "id": 341_736, "title": "1", "long_title": "Start"}
                        ]
                    }
                }]
            }
        }));
    });
    let cover = server.mock(|when, then| {
        when.method(GET).path("/intl-cover.jpg");
        then.status(200).body("intl cover");
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("fail")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--only")
        .arg("cover")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(
        fs::read_to_string(downloaded_file_path(&json, "cover")?)?,
        "intl cover"
    );
    season.assert_calls(1);
    cover.assert_calls(1);
    Ok(())
}

#[test]
fn plan_selection_required_input_fails_before_credential_preflight_renewal() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("plan")
        .arg("ss123")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("season links require an explicit selection"));
    refresh_mock.assert_calls(0);
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    Ok(())
}

#[test]
fn download_archive_cancel_reports_preflight_json() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let mut command = archive_download_command(
        &credential_file,
        &server,
        &output_dir,
        &archive_file,
        Some("cancel"),
    )?;
    command.arg("--progress-json");
    let output = command.assert().success().get_output().clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(json["status"], "canceled");
    assert_eq!(
        json["preflight"]["archived_records"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert!(
        json["preflight"]["output_conflict"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("Mock video"))
    );
    let events = json_lines(&output.stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_cancelled"
            && event["completed_entries"] == 0
            && event["error"] == "archive or output conflict requires a decision"
    }));
    Ok(())
}

#[test]
fn download_archive_progress_json_cancel_suppresses_plaintext_preflight() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let output = archive_download_command_without_json(
        &credential_file,
        &server,
        &output_dir,
        &archive_file,
        Some("cancel"),
    )?
    .arg("--progress-json")
    .assert()
    .success()
    .get_output()
    .clone();
    let stderr_text = String::from_utf8_lossy(&output.stderr);
    let stdout_text = String::from_utf8(output.stdout)?;
    let events = json_lines(&output.stderr)?;

    assert_eq!(stdout_text.trim(), "download canceled");
    assert!(!stderr_text.contains("possible duplicate download"));
    assert!(!stderr_text.contains("archive record:"));
    assert!(events.iter().any(|event| {
        event["type"] == "plan_cancelled"
            && event["completed_entries"] == 0
            && event["error"] == "archive or output conflict requires a decision"
    }));
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_cancel_defers_credential_preflight_renewal() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    mock_minimal_download(&server);
    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_response = app_play_view_response_frame("https://app.example/video.m4s")?;
    let old_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 AUTO_ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--on-duplicate")
        .arg("cancel")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(json["status"], "canceled");
    old_app_playurl.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_cancel_defers_stored_tv_preflight_renewal() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    mock_minimal_download(&server);
    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_response = app_play_view_response_frame("https://app.example/video.m4s")?;
    let old_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 OLD_TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 NEW_TV_ACCESS")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--on-duplicate")
        .arg("cancel")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let json: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(json["status"], "canceled");
    old_app_playurl.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .tv_access_key
            .as_deref(),
        Some("NEW_TV_ACCESS")
    );
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_plan_after_auth_failure_with_fresh_refreshable_access_key()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    mock_minimal_video_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).header("grpc-status", "16");
    });
    let app_response = app_play_view_response_frame(&format!("{}/video.m4s", server.base_url()))?;
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 AUTO_ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .arg("--progress-json")
        .assert()
        .success()
        .get_output()
        .clone();
    let report: Value = serde_json::from_slice(&output.stdout)?;
    let events = json_object_lines(&output.stderr)?;

    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    assert!(!events.iter().any(|event| event["type"] == "plan_failed"));
    assert!(events.iter().any(|event| event["type"] == "plan_completed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    stale_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_plan_after_app_http_forbidden_with_fresh_refreshable_access_key()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    mock_minimal_video_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(403);
    });
    let app_response = app_play_view_response_frame(&format!("{}/video.m4s", server.base_url()))?;
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 AUTO_ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let report: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    stale_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_when_app_uses_intl_tv_key() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BiliIntlOauth2)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BiliIntlOauth2,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BiliIntlOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::Android),
    )?;
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = store.load_profiles()?;
    profiles.set_profile(
        "intl",
        Credentials::default()
            .with_access_key("ACCESS_SECRET")
            .with_tv_access_key("TV_SECRET"),
    )?;
    let mut metadata = profiles.profile_metadata("intl")?;
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_checked_at_unix_millis(9_000_000_000_000),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    store.save_profiles(&profiles)?;

    mock_minimal_video_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/intl/passport-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 TV_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200)
            .header("grpc-status", "16")
            .header("grpc-message", "access%20key%20expired");
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("access key expired"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    app_playurl.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_when_pgc_app_http_status_used_tv_key()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BiliIntlOauth2)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BiliIntlOauth2,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BiliIntlOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::Android),
    )?;
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = store.load_profiles()?;
    profiles.set_profile(
        "intl",
        Credentials::default()
            .with_access_key("ACCESS_SECRET")
            .with_tv_access_key("TV_SECRET"),
    )?;
    let mut metadata = profiles.profile_metadata("intl")?;
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_checked_at_unix_millis(9_000_000_000_000),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    store.save_profiles(&profiles)?;

    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.pgc.gateway.player.v2.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 TV_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(401).body("tv key unauthorized");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/intl/passport-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--app-pgc-grpc-base")
        .arg(server.base_url())
        .arg("--intl-passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("401 Unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    app_playurl.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_when_pgc_app_grpc_status_used_tv_key()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BiliIntlOauth2)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BiliIntlOauth2,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BiliIntlOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::Android),
    )?;
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = store.load_profiles()?;
    profiles.set_profile(
        "intl",
        Credentials::default()
            .with_access_key("ACCESS_SECRET")
            .with_tv_access_key("TV_SECRET"),
    )?;
    let mut metadata = profiles.profile_metadata("intl")?;
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_checked_at_unix_millis(9_000_000_000_000),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    store.save_profiles(&profiles)?;

    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.pgc.gateway.player.v2.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 TV_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).header("grpc-status", "16");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/intl/passport-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--app-pgc-grpc-base")
        .arg(server.base_url())
        .arg("--intl-passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("APP playurl gRPC request failed"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    app_playurl.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_for_authenticated_feed_cookie_failure()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "not logged in"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("not logged in"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    history.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_for_authenticated_feed_http_status()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(401).body("unauthorized");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("401 Unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    history.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_for_wbi_nav_http_status() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let nav = server.mock(|when, then| {
        when.method(GET).path("/api/x/web-interface/nav");
        then.status(401).body("unauthorized");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(format!("{}/api", server.base_url()))
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("recommendations")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("401 Unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    nav.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_generic_key_for_video_metadata_http_status()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let view = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(401).body("unauthorized");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("401 Unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    view.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_complete_deferred_refresh_for_authenticated_feed_cookie_failure()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "not logged in"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("not logged in"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    history.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_fresh_web_cookie_after_authenticated_feed_failure() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=old;bili_jct=OLD_CSRF"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_cookie(CredentialRefreshSecret::default().with_refresh_token("OLD_COOKIE_REFRESH"));
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;

    let stale_history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "账号未登录"
        }));
    });
    let refresh_mocks = mock_web_cookie_refresh(&server);
    let refreshed_history = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=new;bili_jct=NEW_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "cursor": {
                    "max": 170_001,
                    "view_at": 1_700_000_000_i64,
                    "business": "archive"
                },
                "list": [{
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "title": "History video",
                    "pic": format!("{}/cover.jpg", server.base_url()),
                    "duration": 3,
                    "author_mid": 1,
                    "author_name": "Tester",
                    "history": {
                        "oid": 170_001,
                        "cid": 9988,
                        "page": 1,
                        "business": "archive"
                    }
                }]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/cover.jpg");
        then.status(200).body("cover");
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--web-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("cover")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;

    assert_eq!(report["entries"][0]["files"][0]["kind"], "cover");
    assert_eq!(
        CredentialStore::new(credential_file)
            .load()?
            .cookie
            .as_deref(),
        Some("SESSDATA=new;bili_jct=NEW_CSRF")
    );
    stale_history.assert_calls(1);
    refresh_mocks.assert_called_once();
    refreshed_history.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_app_access_key_when_required_cookie_is_stale_but_present()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(1),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let history_first_page = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/history/cursor")
            .query_param("max", "0")
            .query_param("view_at", "0")
            .query_param("business", "")
            .query_param("type", "archive")
            .query_param("ps", "20")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "cursor": {
                    "max": 170_001,
                    "view_at": 1_700_000_000_i64,
                    "business": "archive"
                },
                "list": [{
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "title": "History video",
                    "pic": "https://example.invalid/history.jpg",
                    "duration": 3,
                    "author_mid": 1,
                    "author_name": "Tester",
                    "history": {
                        "oid": 170_001,
                        "cid": 9988,
                        "page": 1,
                        "business": "archive"
                    }
                }]
            }
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200)
            .header("grpc-status", "16")
            .header("grpc-message", "access%20key%20expired");
    });
    let app_response = app_play_view_response_frame(&format!("{}/video.m4s", server.base_url()))?;
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 AUTO_ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--credential-stale-after-seconds")
        .arg("1")
        .arg("download")
        .arg("history")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let report: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    history_first_page.assert_calls(2);
    stale_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_app_access_key_after_http_unauthorized_status() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    mock_minimal_video_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(401).body("unauthorized");
    });
    let app_response = app_play_view_response_frame(&format!("{}/video.m4s", server.base_url()))?;
    let refreshed_app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 AUTO_ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200).body(app_response.clone());
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("v".repeat(1000));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .clone();
    let report: Value = serde_json::from_slice(&output.stdout)?;

    assert_eq!(report["entries"][0]["files"][0]["kind"], "video");
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    stale_app_playurl.assert_calls(1);
    refresh_mock.assert_calls(1);
    refreshed_app_playurl.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_for_optional_web_api_auth_like_failure() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let favorite = server.mock(|when, then| {
        when.method(GET)
            .path("/x/v3/fav/resource/list")
            .query_param("media_id", "456")
            .query_param("pn", "1")
            .query_param("ps", "20")
            .query_param("order", "mtime")
            .query_param("type", "0")
            .query_param("tid", "0")
            .query_param("platform", "web")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -403,
            "message": "unauthorized"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("fav456")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    favorite.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_for_optional_web_api_not_logged_in() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let favorite = server.mock(|when, then| {
        when.method(GET)
            .path("/x/v3/fav/resource/list")
            .query_param("media_id", "456")
            .query_param("pn", "1")
            .query_param("ps", "20")
            .query_param("order", "mtime")
            .query_param("type", "0")
            .query_param("tid", "0")
            .query_param("platform", "web")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "账号未登录"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("fav456")
        .arg("--select")
        .arg("latest")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("账号未登录"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    favorite.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_for_app_area_restricted_status() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    mock_minimal_video_metadata(&server);
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let app_playurl = server.mock(|when, then| {
        when.method(POST)
            .path("/bilibili.app.playurl.v1.PlayURL/PlayView")
            .header("content-type", "application/grpc")
            .header("authorization", "identify_v1 ACCESS_SECRET")
            .header_exists("x-bili-metadata-bin")
            .header_missing("cookie");
        then.status(200)
            .header("grpc-status", "7")
            .header("grpc-message", "area%20restricted");
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--app-grpc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--playurl-mode")
        .arg("app")
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("area restricted"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    app_playurl.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_reruns_duplicate_preflight_after_deferred_refresh() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_intl_access_key_profile(&credential_file, "AUTO_ACCESS_SECRET")?;
    let fresh_season =
        mock_intl_episode_metadata(&server, "AUTO_ACCESS_SECRET", "Fresh Intl Season", 7, 70);
    let fresh_playurl = mock_intl_episode_playurl(
        &server,
        "AUTO_ACCESS_SECRET",
        70,
        &format!("{}/fresh-video.m4s", server.base_url()),
    );
    let fresh_video = server.mock(|when, then| {
        when.method(GET).path("/fresh-video.m4s");
        then.status(200).body("fresh video");
    });

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .success();

    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_season =
        mock_intl_episode_metadata(&server, "ACCESS_SECRET", "Stale Intl Season", 8, 80);
    let stale_playurl = mock_intl_episode_playurl(
        &server,
        "ACCESS_SECRET",
        80,
        &format!("{}/stale-video.m4s", server.base_url()),
    );

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("--on-duplicate replace, keep-both, or cancel"));
    assert!(output_dir.join("Fresh Intl Season").exists());
    assert!(!output_dir.join("Stale Intl Season").exists());
    fresh_video.assert_calls(1);
    stale_season.assert_calls(1);
    stale_playurl.assert_calls(1);
    fresh_season.assert_calls(2);
    fresh_playurl.assert_calls(2);
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_refreshes_before_duplicate_preflight_for_stale_plan_conflict()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_intl_access_key_profile(&credential_file, "ACCESS_SECRET")?;
    let stale_season =
        mock_intl_episode_metadata(&server, "ACCESS_SECRET", "Stale Intl Season", 8, 80);
    let stale_playurl = mock_intl_episode_playurl(
        &server,
        "ACCESS_SECRET",
        80,
        &format!("{}/stale-video.m4s", server.base_url()),
    );
    let stale_video = server.mock(|when, then| {
        when.method(GET).path("/stale-video.m4s");
        then.status(200).body("stale video");
    });

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .success();

    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let fresh_season =
        mock_intl_episode_metadata(&server, "AUTO_ACCESS_SECRET", "Fresh Intl Season", 7, 70);
    let fresh_playurl = mock_intl_episode_playurl(
        &server,
        "AUTO_ACCESS_SECRET",
        70,
        &format!("{}/fresh-video.m4s", server.base_url()),
    );
    let fresh_video = server.mock(|when, then| {
        when.method(GET).path("/fresh-video.m4s");
        then.status(200).body("fresh video");
    });

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .success();

    assert!(output_dir.join("Stale Intl Season").exists());
    assert!(output_dir.join("Fresh Intl Season").exists());
    stale_season.assert_calls(2);
    stale_playurl.assert_calls(2);
    stale_video.assert_calls(1);
    fresh_season.assert_calls(1);
    fresh_playurl.assert_calls(1);
    fresh_video.assert_calls(1);
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_cancel_reports_duplicate_after_deferred_refresh() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_intl_access_key_profile(&credential_file, "AUTO_ACCESS_SECRET")?;
    let fresh_season =
        mock_intl_episode_metadata(&server, "AUTO_ACCESS_SECRET", "Fresh Intl Season", 7, 70);
    let fresh_playurl = mock_intl_episode_playurl(
        &server,
        "AUTO_ACCESS_SECRET",
        70,
        &format!("{}/fresh-video.m4s", server.base_url()),
    );
    let fresh_video = server.mock(|when, then| {
        when.method(GET).path("/fresh-video.m4s");
        then.status(200).body("fresh video");
    });

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .success();

    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let stale_season =
        mock_intl_episode_metadata(&server, "ACCESS_SECRET", "Stale Intl Season", 8, 80);
    let stale_playurl = mock_intl_episode_playurl(
        &server,
        "ACCESS_SECRET",
        80,
        &format!("{}/stale-video.m4s", server.base_url()),
    );

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--on-duplicate")
        .arg("cancel")
        .arg("--json")
        .arg("--progress-json")
        .assert()
        .success()
        .get_output()
        .clone();
    let report: Value = serde_json::from_slice(&output.stdout)?;
    let events = json_object_lines(&output.stderr)?;

    assert_eq!(report["status"], "canceled");
    assert!(
        report["preflight"]["output_conflict"]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("Fresh Intl Season"))
    );
    assert!(events.iter().any(|event| {
        event["type"] == "plan_cancelled"
            && event["completed_entries"] == 0
            && event["error"] == "archive or output conflict requires a decision"
    }));
    assert!(output_dir.join("Fresh Intl Season").exists());
    assert!(!output_dir.join("Stale Intl Season").exists());
    fresh_video.assert_calls(1);
    stale_season.assert_calls(1);
    stale_playurl.assert_calls(1);
    fresh_season.assert_calls(2);
    fresh_playurl.assert_calls(2);
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn download_archive_does_not_refresh_for_generic_api_bad_request() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let season_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/intl/gateway/v2/ogv/view/app/season")
            .query_param("ep_id", "341736")
            .query_param("access_key", "ACCESS_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -400,
            "message": "invalid parameter: ep_id"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--intl-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("download")
        .arg("https://www.bilibili.tv/en/play/34613/341736")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;

    assert!(stderr.contains("invalid parameter: ep_id"));
    season_mock.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_for_pgc_web_failure_before_proxy() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    let official_playurl = server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "账号未登录"
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("账号未登录"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    official_playurl.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_does_not_refresh_for_restricted_proxy_http_auth_status_without_key_evidence()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let proxy_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param("access_key", "ACCESS_SECRET")
            .header_missing("cookie");
        then.status(401).body("proxy token expired");
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!(
            "hk={}/proxy-playurl?proxy_token=PROXY_SECRET",
            server.base_url()
        ))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--json")
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(stderr.contains("401 Unauthorized"));
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("ACCESS_SECRET")
    );
    proxy_mock.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
#[allow(clippy::too_many_lines)]
fn download_archive_retries_restricted_proxy_after_deferred_credential_refresh()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/view/web/season")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 123,
                "title": "Restricted Season",
                "episodes": [
                    {"aid": 10, "bvid": "BV1aa", "cid": 100, "id": 1000, "ep_id": 1000, "title": "1", "long_title": "Start"}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/pgc/player/web/v2/playurl")
            .query_param("ep_id", "1000");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -40301,
            "message": "area restricted"
        }));
    });
    let stale_proxy_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param("access_key", "ACCESS_SECRET")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "账号未登录"
        }));
    });
    let refreshed_proxy_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/proxy-playurl")
            .query_param("ep_id", "1000")
            .query_param("area", "hk")
            .query_param("access_key", "AUTO_ACCESS_SECRET")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "timelength": 3000,
            "accept_quality": [80],
            "accept_description": ["1080P"],
            "support_formats": [{"quality": 80, "new_description": "1080P"}],
            "dash": {
                "duration": 3,
                "video": [{
                    "id": 80,
                    "baseUrl": format!("{}/video.m4s", server.base_url()),
                    "base_url": format!("{}/video.m4s", server.base_url())
                }],
                "audio": []
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    mock_empty_player_v2(&server, "10", "100");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--pgc-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .arg("--credential-preflight")
        .arg("renew")
        .arg("--restricted-area")
        .arg("hk")
        .arg("--restricted-area-proxy")
        .arg(format!("hk={}/proxy-playurl", server.base_url()))
        .arg("download")
        .arg("ep1000")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--only")
        .arg("video")
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--no-cover")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;

    assert_eq!(
        report["entries"][0]["files"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .access_key
            .as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    refresh_mock.assert_calls(1);
    stale_proxy_mock.assert_calls(1);
    refreshed_proxy_mock.assert_calls(1);
    Ok(())
}

#[test]
fn download_archive_progress_json_reports_preflight_failure() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    let mut command =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?;
    command
        .arg("--progress-json")
        .arg("--output-template")
        .arg("{unknown}");
    let output = command.assert().failure().get_output().stderr.clone();
    let stderr = String::from_utf8_lossy(&output);
    assert!(stderr.contains("unknown download path template placeholder"));
    let events = json_object_lines(&output)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_failed"
            && event["completed_entries"] == 0
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("unknown download path template placeholder"))
    }));
    Ok(())
}

#[test]
fn download_archive_progress_json_reports_plan_failure() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("not-a-valid-input")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--json")
        .arg("--progress-json");
    let stderr = command.assert().failure().get_output().stderr.clone();
    let stderr_text = String::from_utf8_lossy(&stderr);
    assert!(stderr_text.contains("not-a-valid-input"));
    let events = json_object_lines(&stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_failed"
            && event["title"] == "not-a-valid-input"
            && event["completed_entries"] == 0
    }));
    Ok(())
}

#[test]
fn download_archive_json_requires_explicit_duplicate_decision() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let mut command =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?;
    command.arg("--progress-json");
    let stderr = command.assert().failure().get_output().stderr.clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("--on-duplicate replace, keep-both, or cancel")
    );
    let events = json_object_lines(&stderr)?;
    assert!(events.iter().any(|event| {
        event["type"] == "plan_failed"
            && event["completed_entries"] == 0
            && event["error"]
                .as_str()
                .is_some_and(|error| error.contains("--on-duplicate replace, keep-both, or cancel"))
    }));
    Ok(())
}

#[test]
fn download_archive_progress_json_reports_save_failure_without_completion() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    let archive_temp_file = temp.path().join("archive.json.bbdown-archive-tmp");
    mock_minimal_download(&server);
    fs::create_dir(&archive_temp_file)?;

    let mut command =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?;
    command.arg("--progress-json");
    let output = command.output()?;
    assert!(!output.status.success());
    let stderr = output.stderr;

    let stderr_text = String::from_utf8_lossy(&stderr);
    assert!(stderr_text.contains("failed to save archive"));
    let events = json_object_lines(&stderr)?;
    let terminal_events = events
        .iter()
        .filter(|event| {
            matches!(
                event["type"].as_str(),
                Some("plan_completed" | "plan_failed" | "plan_cancelled")
            )
        })
        .collect::<Vec<_>>();
    assert!(
        !terminal_events
            .iter()
            .any(|event| event["type"] == "plan_completed")
    );
    let last_terminal = terminal_events
        .last()
        .ok_or_else(|| anyhow::anyhow!("missing terminal progress events"))?;
    assert_eq!(last_terminal["type"], "plan_failed");
    assert_eq!(last_terminal["completed_entries"], 1);
    assert!(
        last_terminal["error"]
            .as_str()
            .is_some_and(|error| error.contains("failed to save archive"))
    );
    Ok(())
}

#[test]
fn download_archive_keep_both_uses_suffixed_output_dir() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let output = archive_download_command(
        &credential_file,
        &server,
        &output_dir,
        &archive_file,
        Some("keep-both"),
    )?
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;

    assert!(
        json["output_dir"]
            .as_str()
            .is_some_and(|path| path.ends_with("Mock video (2)"))
    );
    assert!(output_dir.join("Mock video").exists());
    assert!(output_dir.join("Mock video (2)").exists());
    assert_eq!(archive["records"].as_array().map(Vec::len), Some(2));
    Ok(())
}

#[cfg(unix)]
#[test]
fn download_archive_symlink_updates_target_archive() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let shared_dir = temp.path().join("shared");
    let archive_target = shared_dir.join("archive.json");
    let archive_link = temp.path().join("archive-link.json");
    fs::create_dir_all(&shared_dir)?;
    fs::write(&archive_target, "{\"records\":[]}")?;
    std::os::unix::fs::symlink(&archive_target, &archive_link)?;
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_link, None)?
        .assert()
        .success();
    let archive: Value = serde_json::from_slice(&fs::read(&archive_target)?)?;

    assert!(
        fs::symlink_metadata(&archive_link)?
            .file_type()
            .is_symlink()
    );
    assert_eq!(archive["records"].as_array().map(Vec::len), Some(1));
    assert!(output_dir.join("Mock video").exists());
    assert!(
        !temp
            .path()
            .join("archive-link.json.bbdown-archive-backup")
            .exists()
    );
    Ok(())
}

#[test]
fn download_archive_keep_both_allows_archive_inside_old_output_root() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = output_dir.join("Mock video").join("archive.json");
    mock_minimal_download(&server);
    fs::create_dir_all(output_dir.join("Mock video"))?;

    let output = archive_download_command(
        &credential_file,
        &server,
        &output_dir,
        &archive_file,
        Some("keep-both"),
    )?
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;

    assert!(
        json["output_dir"]
            .as_str()
            .is_some_and(|path| path.ends_with("Mock video (2)"))
    );
    assert!(output_dir.join("Mock video").join("archive.json").exists());
    assert!(output_dir.join("Mock video (2)").exists());
    assert_eq!(archive["records"].as_array().map(Vec::len), Some(1));
    Ok(())
}

#[test]
fn download_archive_replace_overwrites_existing_file() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    mock_minimal_download(&server);

    let output =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let video_path = downloaded_file_path(&json, "video")?.to_owned();
    fs::write(&video_path, "partial")?;

    let output = archive_download_command(
        &credential_file,
        &server,
        &output_dir,
        &archive_file,
        Some("replace"),
    )?
    .assert()
    .success()
    .get_output()
    .stdout
    .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;

    assert_eq!(fs::read_to_string(&video_path)?, "video");
    assert_eq!(downloaded_file_path(&json, "video")?, video_path);
    assert_eq!(archive["records"].as_array().map(Vec::len), Some(1));
    Ok(())
}

#[test]
fn danmaku_update_help_lists_policy_and_rejects_unknown_values() -> anyhow::Result<()> {
    let help = bbdown_command()?
        .args(["danmaku", "update", "--help"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let help = String::from_utf8(help)?;
    assert!(help.contains("--update-policy <POLICY>"));
    assert!(help.contains("legacy"));
    assert!(help.contains("preserve"));

    bbdown_command()?
        .args([
            "danmaku",
            "update",
            "av170001",
            "--archive-file",
            "archive.json",
            "--update-policy",
            "strict",
        ])
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "possible values: legacy, preserve",
        ));
    Ok(())
}

#[test]
fn danmaku_update_preserve_keeps_xml_history_and_rebuilds_ass() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = temp.path().join("archive.json");
    let xml_path = entry_dir.join("danmaku.xml");
    let ass_path = entry_dir.join("danmaku.ass");
    fs::create_dir_all(&entry_dir)?;
    let existing_xml = concat!(
        "<!-- keep this comment -->\n",
        "<i custom=\"retain\"><meta unknown=\"yes\">raw</meta>",
        "<d p=\"1,1,25,0,0,0,0,000101\" custom=\"first\">old text</d>",
        "<d p=\"1,1,25,0,0,0,0,101\" custom=\"duplicate\">old text</d>",
        "</i>"
    );
    let existing_ass = concat!(
        "[Script Info]\nTitle: Custom title\n\n",
        "[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n",
        "Style: Custom,Arial,24,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,1,0,2,10,10,10,1\n\n",
        "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        "Dialogue: 0,0:00:01.00,0:00:02.00,Custom,,0,0,0,,user event\n"
    );
    fs::write(&xml_path, existing_xml)?;
    fs::write(&ass_path, existing_ass)?;
    write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body(concat!(
            "<i><d p=\"9,2,30,777,1,1,1,101\" custom=\"source-change\">source changed text</d>",
            "<d p=\"2,1,25,0,0,0,0,202\">old text</d></i>"
        ));
    });

    let output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--danmaku-format", "xml,ass", "--update-policy", "preserve"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let merged_xml = fs::read_to_string(&xml_path)?;
    let merged_ass = fs::read(&ass_path)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(json["policy"], "preserve");
    assert_eq!(json["report"]["entries"][0]["appended_comments"], 1);
    assert_eq!(json["ass_statistics"][0]["generated_events"], 3);
    assert!(json["ass_statistics"][0]["preserved_existing_events"].is_null());
    assert!(json["ass_statistics"][0]["appended_events"].is_null());
    assert!(merged_xml.contains("<!-- keep this comment -->"));
    assert!(merged_xml.contains("custom=\"retain\""));
    assert!(merged_xml.contains("unknown=\"yes\""));
    assert_eq!(merged_xml.matches("custom=\"first\"").count(), 1);
    assert_eq!(merged_xml.matches("custom=\"duplicate\"").count(), 1);
    assert!(merged_xml.contains("p=\"1,1,25,0,0,0,0,000101\" custom=\"first\">old text"));
    assert!(merged_xml.contains("p=\"1,1,25,0,0,0,0,101\" custom=\"duplicate\">old text"));
    assert!(merged_xml.contains("p=\"2,1,25,0,0,0,0,202\">old text"));
    assert!(!merged_xml.contains("source changed text"));
    let merged_xml_after_first = fs::read(&xml_path)?;

    let expected_ass = render_ass_for_merged_xml_via_legacy_cli(&merged_xml)?;
    assert_eq!(expected_ass, merged_ass);

    let second_output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--danmaku-format", "xml,ass", "--update-policy", "preserve"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let second_json: Value = serde_json::from_slice(&second_output)?;
    danmaku_mock.assert_calls(2);
    assert_eq!(second_json["report"]["entries"][0]["appended_comments"], 0);
    assert_eq!(fs::read(&xml_path)?, merged_xml_after_first);
    assert_eq!(fs::read(&ass_path)?, merged_ass);
    let rebuilt_ass = String::from_utf8(merged_ass)?;
    assert!(!rebuilt_ass.contains("Custom title"));
    assert!(!rebuilt_ass.contains("Style: Custom,Arial"));
    assert!(!rebuilt_ass.contains("user event"));
    assert!(rebuilt_ass.contains("old text"));
    Ok(())
}

#[test]
fn danmaku_update_preserve_failure_keeps_original_sidecars_and_archive_bytes() -> anyhow::Result<()>
{
    for fetched_result in ["malformed-old", "malformed-xml", "http-error"] {
        let server = MockServer::start();
        let temp = tempfile::tempdir()?;
        let credential_file = temp.path().join("credentials.json");
        let output_root = temp.path().join("downloads").join("Mock video");
        let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
        let archive_file = temp.path().join("archive.json");
        let xml_path = entry_dir.join("danmaku.xml");
        let ass_path = entry_dir.join("danmaku.ass");
        fs::create_dir_all(&entry_dir)?;
        let original_xml = if fetched_result == "malformed-old" {
            b"<i><d broken>".as_slice()
        } else {
            b"<i custom=\"keep\"><d p=\"1,1,25,0,0,0,0,0\">old</d></i>".as_slice()
        };
        let original_ass = b"[Script Info]\nTitle: keep\n[Events]\nDialogue: original\n";
        fs::write(&xml_path, original_xml)?;
        fs::write(&ass_path, original_ass)?;
        let original_archive =
            write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
        mock_minimal_video_metadata(&server);
        let danmaku_mock = server.mock(|when, then| {
            when.method(GET).path("/2.xml");
            if fetched_result == "malformed-xml" {
                then.status(200).body("<i><d broken>");
            } else if fetched_result == "malformed-old" {
                then.status(200).body("<i><d p=\"2\">new</d></i>");
            } else {
                then.status(503).body("upstream unavailable");
            }
        });

        danmaku_update_command(&credential_file, &server, &archive_file)?
            .args(["--update-policy", "preserve", "--danmaku-format", "xml,ass"])
            .assert()
            .failure();

        // Only fetched payload errors retry; an invalid local baseline does not refetch.
        if fetched_result == "malformed-old" {
            danmaku_mock.assert_calls(1);
        } else {
            danmaku_mock.assert_calls(3);
        }
        assert_eq!(fs::read(&xml_path)?, original_xml);
        assert_eq!(fs::read(&ass_path)?, original_ass);
        assert_eq!(fs::read(&archive_file)?, original_archive);
    }
    Ok(())
}

#[test]
fn danmaku_update_preserve_second_entry_failure_keeps_every_original() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dirs = [
        output_root.join("P001-BV1xx411c7mD-First"),
        output_root.join("P002-BV1xx411c7mD-Second"),
    ];
    let xml_paths = [
        entry_dirs[0].join("danmaku.xml"),
        entry_dirs[1].join("danmaku.xml"),
    ];
    let archive_file = temp.path().join("archive.json");
    for (index, directory) in entry_dirs.iter().enumerate() {
        fs::create_dir_all(directory)?;
        fs::write(
            &xml_paths[index],
            format!("<i custom=\"keep-{index}\"><d p=\"1,1,25,0,0,0,0,0\">old-{index}</d></i>"),
        )?;
    }
    let archive_bytes = serde_json::to_vec_pretty(&serde_json::json!({
        "records": [{
            "content_key": "plan",
            "title": "Mock video",
            "output_dir": output_root,
            "completed_at_unix": 1,
            "entries": [
                {"content_key":"entry-1","index":1,"aid":170_001,"bvid":"BV1xx411c7mD","cid":2,"epid":null,"title":"First","directory":entry_dirs[0],"files":[xml_paths[0]],"mux_output":null},
                {"content_key":"entry-2","index":2,"aid":170_001,"bvid":"BV1xx411c7mD","cid":3,"epid":null,"title":"Second","directory":entry_dirs[1],"files":[xml_paths[1]],"mux_output":null}
            ]
        }]
    }))?;
    fs::write(&archive_file, &archive_bytes)?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pages": [
                    {"page":1,"cid":2,"part":"First","duration":3},
                    {"page":2,"cid":3,"part":"Second","duration":3}
                ]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/tag/archive/tags")
            .query_param("aid", "170001");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code":0,"data":[]}));
    });
    let first_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body("<i><d p=\"2,1,25,0,0,0,0,0\">new-1</d></i>");
    });
    let second_mock = server.mock(|when, then| {
        when.method(GET).path("/3.xml");
        then.status(503).body("upstream unavailable");
    });
    let original_xml = [fs::read(&xml_paths[0])?, fs::read(&xml_paths[1])?];

    danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--select", "all", "--update-policy", "preserve"])
        .assert()
        .failure();

    first_mock.assert_calls(1);
    second_mock.assert_calls(3);
    assert_eq!(fs::read(&xml_paths[0])?, original_xml[0]);
    assert_eq!(fs::read(&xml_paths[1])?, original_xml[1]);
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    Ok(())
}

#[test]
fn danmaku_update_preserve_allows_archive_at_unused_legacy_temp_name() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-source");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, "<i><d p=\"1,1,25,0,0,0,0,0\">old</d></i>")?;
    write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body("<i><d p=\"1,1,25,0,0,0,0,0\">old</d><d p=\"2,1,25,0,0,0,0,0\">new</d></i>");
    });

    let output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--update-policy", "preserve"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(json["policy"], "preserve");
    assert!(fs::read_to_string(&xml_path)?.contains("new"));
    assert!(serde_json::from_slice::<Value>(&fs::read(&archive_file)?).is_ok());
    Ok(())
}

#[cfg(unix)]
#[test]
fn danmaku_update_preserve_keeps_archive_symlink_and_updates_its_target() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_target = temp.path().join("archive-target.json");
    let archive_link = temp.path().join("archive.json");
    let xml_path = entry_dir.join("danmaku.xml");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, "<i><d p=\"1,1,25,0,0,0,0,0\">old</d></i>")?;
    write_mock_danmaku_update_archive(&archive_target, &output_root, &entry_dir, &xml_path)?;
    std::os::unix::fs::symlink(&archive_target, &archive_link)?;
    let original_target = fs::read(&archive_target)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body("<i><d p=\"1,1,25,0,0,0,0,0\">old</d><d p=\"2,1,25,0,0,0,0,0\">new</d></i>");
    });

    let output = danmaku_update_command(&credential_file, &server, &archive_link)?
        .args(["--update-policy", "preserve"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(json["policy"], "preserve");
    assert!(
        fs::symlink_metadata(&archive_link)?
            .file_type()
            .is_symlink()
    );
    assert_ne!(fs::read(&archive_target)?, original_target);
    assert_eq!(fs::read(&archive_link)?, fs::read(&archive_target)?);
    Ok(())
}

#[test]
fn danmaku_update_preserve_ass_only_rebuilds_from_fetched_xml() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = temp.path().join("archive.json");
    let ass_path = entry_dir.join("danmaku.ass");
    let xml_path = entry_dir.join("danmaku.xml");
    fs::create_dir_all(&entry_dir)?;
    fs::write(
        &ass_path,
        concat!(
            "[Script Info]\nTitle: custom\n\n[V4+ Styles]\nFormat: Name, Fontname\n",
            "Style: Existing,Arial\n\n[Events]\n",
            "Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
            "Dialogue: 0,0:00:01.00,0:00:02.00,Existing,,0,0,0,,user-only event\n"
        ),
    )?;
    write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &ass_path)?;
    assert!(
        !xml_path.exists(),
        "the refresh must start without an XML baseline"
    );
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body(concat!(
            "<i><d p=\"1,1,25,0,0,0,0,101\">old</d>",
            "<d p=\"2,1,25,0,0,0,0,202\">new</d></i>"
        ));
    });

    let first_output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--update-policy", "preserve", "--danmaku-format", "ass"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let first_json: Value = serde_json::from_slice(&first_output)?;
    let after_first = fs::read(&ass_path)?;
    let second_output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--update-policy", "preserve", "--danmaku-format", "ass"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let second_json: Value = serde_json::from_slice(&second_output)?;

    danmaku_mock.assert_calls(2);
    assert_eq!(first_json["ass_statistics"][0]["generated_events"], 2);
    assert_eq!(second_json["ass_statistics"][0]["generated_events"], 2);
    assert_eq!(fs::read(&ass_path)?, after_first);
    let rebuilt_ass = fs::read_to_string(&ass_path)?;
    assert!(rebuilt_ass.contains("old"));
    assert!(rebuilt_ass.contains("new"));
    assert!(!rebuilt_ass.contains("Title: custom"));
    assert!(!rebuilt_ass.contains("Style: Existing,Arial"));
    assert!(!rebuilt_ass.contains("user-only event"));
    Ok(())
}

#[test]
fn danmaku_update_preserve_ass_only_rebuilds_from_xml_with_entities() -> anyhow::Result<()> {
    let first_server = MockServer::start();
    let second_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = temp.path().join("archive.json");
    let xml_path = entry_dir.join("danmaku.xml");
    let ass_path = entry_dir.join("danmaku.ass");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&ass_path, "")?;
    write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &ass_path)?;

    let old_comment = concat!(
        "<d p=\"1,1,25,16777215,0,0,0,0\">",
        "literal &amp;amp;lt; &amp;amp;amp;\nsecond {line}",
        "</d>"
    );
    mock_minimal_video_metadata(&first_server);
    let initial_danmaku = first_server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body(format!("<i>{old_comment}</i>"));
    });

    let initial_output = danmaku_update_command(&credential_file, &first_server, &archive_file)?
        .args(["--danmaku-format", "ass"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let initial_json: Value = serde_json::from_slice(&initial_output)?;
    let renderer_ass = fs::read_to_string(&ass_path)?;
    let rendered_old_text = "literal &amp;lt; &amp;amp;\\Nsecond \\{line\\}";

    initial_danmaku.assert_calls(1);
    assert_eq!(initial_json["entries"][0]["appended_comments"], 1);
    assert!(renderer_ass.contains("Dialogue:"));
    assert!(renderer_ass.contains(rendered_old_text));

    fs::remove_file(&xml_path)?;
    let mut archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;
    let files = archive["records"][0]["entries"][0]["files"]
        .as_array_mut()
        .ok_or_else(|| anyhow::anyhow!("archive entry files must be an array"))?;
    files.retain(|path| path.as_str() != Some(xml_path.to_string_lossy().as_ref()));
    fs::write(&archive_file, serde_json::to_vec(&archive)?)?;
    assert!(!xml_path.exists(), "the refresh must have no XML baseline");

    mock_minimal_video_metadata(&second_server);
    let refreshed_danmaku = second_server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body(format!(
            "<i>{old_comment}<d p=\"2,1,25,16777215,0,0,0,0\">new comment</d></i>"
        ));
    });

    let first_refresh_output =
        danmaku_update_command(&credential_file, &second_server, &archive_file)?
            .args(["--update-policy", "preserve", "--danmaku-format", "ass"])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
    let first_refresh_json: Value = serde_json::from_slice(&first_refresh_output)?;
    let after_first_refresh = fs::read(&ass_path)?;
    let first_refresh_ass = String::from_utf8(after_first_refresh.clone())?;

    assert_eq!(first_refresh_json["policy"], "preserve");
    assert_eq!(
        first_refresh_json["ass_statistics"][0]["generated_events"],
        2
    );
    assert_eq!(first_refresh_ass.matches(rendered_old_text).count(), 1);
    assert_eq!(first_refresh_ass.matches("new comment").count(), 1);
    assert!(!first_refresh_ass.contains("Title: custom"));

    let second_refresh_output =
        danmaku_update_command(&credential_file, &second_server, &archive_file)?
            .args(["--update-policy", "preserve", "--danmaku-format", "ass"])
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
    let second_refresh_json: Value = serde_json::from_slice(&second_refresh_output)?;

    refreshed_danmaku.assert_calls(2);
    assert_eq!(
        second_refresh_json["ass_statistics"][0]["generated_events"],
        2
    );
    assert_eq!(fs::read(&ass_path)?, after_first_refresh);
    Ok(())
}

#[test]
fn danmaku_update_archive_appends_xml_and_writes_ass() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let output_root = output_dir.join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = temp.path().join("archive.json");
    let xml_path = entry_dir.join("danmaku.xml");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    fs::write(
        &archive_file,
        serde_json::to_vec_pretty(&serde_json::json!({
            "records": [{
                "content_key": "plan|aid=170001;cid=2",
                "title": "Mock video",
                "output_dir": output_root.clone(),
                "completed_at_unix": 1,
                "entries": [{
                    "content_key": "aid=170001;cid=2",
                    "index": 1,
                    "aid": 170_001,
                    "bvid": "BV1xx411c7mD",
                    "cid": 2,
                    "epid": null,
                    "title": "Main",
                    "directory": entry_dir.clone(),
                    "files": [xml_path.clone()],
                    "mux_output": null
                }]
            }]
        }))?,
    )?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("danmaku")
        .arg("update")
        .arg("av170001")
        .arg("--archive-file")
        .arg(&archive_file)
        .arg("--danmaku-format")
        .arg("xml,ass")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    let archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(json["entries"][0]["existing_comments"], 1);
    assert_eq!(json["entries"][0]["fetched_comments"], 2);
    assert_eq!(json["entries"][0]["appended_comments"], 1);
    let merged_xml = fs::read_to_string(&xml_path)?;
    assert_eq!(merged_xml.matches("<d ").count(), 2);
    assert!(entry_dir.join("danmaku.ass").exists());
    assert!(
        archive["records"][0]["content_key"]
            .as_str()
            .is_some_and(|key| key.starts_with("mode=all;danmaku=xml+ass;plan|"))
    );
    assert!(
        archive["records"][0]["entries"][0]["content_key"]
            .as_str()
            .is_some_and(|key| key.starts_with("mode=all;danmaku=xml+ass;aid=170001;cid=2"))
    );
    assert_eq!(
        archive["records"][0]["entries"][0]["files"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert!(
        archive["records"][0]["entries"][0]["files"]
            .as_array()
            .is_some_and(|files| files.iter().any(|path| path
                .as_str()
                .is_some_and(|path| path.ends_with("danmaku.ass"))))
    );
    Ok(())
}

#[test]
fn danmaku_update_overlap_guard_ignores_non_danmaku_archive_entries() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let skipped_root = output_dir.join("Skipped cover");
    let skipped_entry_dir = skipped_root.join("P001-BV1xx411c7mD-Main");
    let eligible_root = output_dir.join("Mock video");
    let eligible_entry_dir = eligible_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = skipped_entry_dir.join("danmaku.xml");
    let cover_path = skipped_entry_dir.join("cover.jpg");
    let eligible_xml_path = eligible_entry_dir.join("danmaku.xml");
    fs::create_dir_all(&skipped_entry_dir)?;
    fs::create_dir_all(&eligible_entry_dir)?;
    fs::write(&cover_path, "cover")?;
    fs::write(
        &eligible_xml_path,
        r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#,
    )?;
    fs::write(
        &archive_file,
        serde_json::to_vec_pretty(&serde_json::json!({
            "records": [
                {
                    "content_key": "mode=cover;plan|aid=170001;cid=2",
                    "title": "Skipped cover",
                    "output_dir": skipped_root,
                    "completed_at_unix": 1,
                    "entries": [{
                        "content_key": "mode=cover;aid=170001;cid=2",
                        "index": 1,
                        "aid": 170_001,
                        "bvid": "BV1xx411c7mD",
                        "cid": 2,
                        "epid": null,
                        "title": "Main",
                        "directory": skipped_entry_dir,
                        "files": [cover_path],
                        "mux_output": null
                    }]
                },
                {
                    "content_key": "plan|aid=170001;cid=2",
                    "title": "Mock video",
                    "output_dir": eligible_root,
                    "completed_at_unix": 1,
                    "entries": [{
                        "content_key": "aid=170001;cid=2",
                        "index": 1,
                        "aid": 170_001,
                        "bvid": "BV1xx411c7mD",
                        "cid": 2,
                        "epid": null,
                        "title": "Main",
                        "directory": eligible_entry_dir,
                        "files": [eligible_xml_path],
                        "mux_output": null
                    }]
                }
            ]
        }))?,
    )?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    let archive: Value = serde_json::from_slice(&fs::read(&archive_file)?)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(json["entries"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        fs::read_to_string(&eligible_xml_path)?
            .matches("<d ")
            .count(),
        2
    );
    assert_eq!(
        archive["records"][0]["content_key"],
        "mode=cover;plan|aid=170001;cid=2"
    );
    assert_eq!(
        archive["records"][1]["entries"][0]["files"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_xml_sidecar() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = entry_dir.join("danmaku.xml");
    fs::create_dir_all(&entry_dir)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &archive_file)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_source_temp_file() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-source");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    assert_eq!(
        fs::read_to_string(&xml_path)?,
        r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#
    );
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_source_download_temp_file()
-> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-source.bbdown-download");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    assert_eq!(
        fs::read_to_string(&xml_path)?,
        r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#
    );
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_source_replace_temp_file() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-source.bbdown-replace");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    assert_eq!(
        fs::read_to_string(&xml_path)?,
        r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#
    );
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_xml_generated_temp_file() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-generated");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_xml_replace_temp_file() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.xml.bbdown-replace");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let stderr = danmaku_update_command(&credential_file, &server, &archive_file)?
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_ass_generated_temp_file() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.ass.bbdown-generated");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let mut command = danmaku_update_command(&credential_file, &server, &archive_file)?;
    command.arg("--danmaku-format").arg("ass");
    let stderr = command.assert().failure().get_output().stderr.clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    danmaku_mock.assert_calls(0);
    Ok(())
}

#[test]
fn danmaku_update_rejects_archive_file_that_overlaps_ass_replace_temp_file() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let xml_path = entry_dir.join("danmaku.xml");
    let archive_file = entry_dir.join("danmaku.ass.bbdown-replace");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, r#"<i><d p="1,1,25,0,0,0,0,0">old</d></i>"#)?;
    let archive_bytes =
        write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200)
            .body(r#"<i><d p="1,1,25,0,0,0,0,0">old</d><d p="2,1,25,0,0,0,0,0">new</d></i>"#);
    });

    let mut command = danmaku_update_command(&credential_file, &server, &archive_file)?;
    command.arg("--danmaku-format").arg("ass");
    let stderr = command.assert().failure().get_output().stderr.clone();

    assert!(
        String::from_utf8_lossy(&stderr).contains("must not overwrite updated danmaku sidecars")
    );
    assert_eq!(fs::read(&archive_file)?, archive_bytes);
    danmaku_mock.assert_calls(0);
    Ok(())
}

fn render_ass_for_merged_xml_via_legacy_cli(xml: &str) -> anyhow::Result<Vec<u8>> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_root = temp.path().join("downloads").join("Mock video");
    let entry_dir = output_root.join("P001-BV1xx411c7mD-Main");
    let archive_file = temp.path().join("archive.json");
    let xml_path = entry_dir.join("danmaku.xml");
    let ass_path = entry_dir.join("danmaku.ass");
    fs::create_dir_all(&entry_dir)?;
    fs::write(&xml_path, xml)?;
    write_mock_danmaku_update_archive(&archive_file, &output_root, &entry_dir, &xml_path)?;
    mock_minimal_video_metadata(&server);
    let danmaku_mock = server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body(xml);
    });

    let output = danmaku_update_command(&credential_file, &server, &archive_file)?
        .args(["--danmaku-format", "xml,ass"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;

    danmaku_mock.assert_calls(1);
    assert_eq!(report["entries"][0]["appended_comments"], 0);
    assert_eq!(fs::read(&xml_path)?, xml.as_bytes());
    Ok(fs::read(ass_path)?)
}

fn danmaku_update_command(
    credential_file: &Path,
    server: &MockServer,
    archive_file: &Path,
) -> anyhow::Result<Command> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--comment-base")
        .arg(server.base_url())
        .arg("danmaku")
        .arg("update")
        .arg("av170001")
        .arg("--archive-file")
        .arg(archive_file)
        .arg("--json");
    Ok(command)
}

fn write_mock_danmaku_update_archive(
    archive_file: &Path,
    output_root: &Path,
    entry_dir: &Path,
    recorded_file: &Path,
) -> anyhow::Result<Vec<u8>> {
    let archive_bytes = serde_json::to_vec_pretty(&serde_json::json!({
        "records": [{
            "content_key": "plan",
            "title": "Mock video",
            "output_dir": output_root.to_path_buf(),
            "completed_at_unix": 1,
            "entries": [{
                "content_key": "entry",
                "index": 1,
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "cid": 2,
                "epid": null,
                "title": "Main",
                "directory": entry_dir.to_path_buf(),
                "files": [recorded_file.to_path_buf()],
                "mux_output": null
            }]
        }]
    }))?;
    fs::write(archive_file, &archive_bytes)?;
    Ok(archive_bytes)
}

#[test]
fn download_archive_rejects_archive_file_as_output_root() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = output_dir.join("Mock video");
    mock_minimal_download(&server);

    let stderr =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();

    assert!(String::from_utf8_lossy(&stderr).contains("must not overlap"));
    assert!(!archive_file.exists());
    Ok(())
}

#[test]
fn download_archive_rejects_archive_file_inside_output_root() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = output_dir.join("Mock video").join("archive.json");
    mock_minimal_download(&server);

    let stderr =
        archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
            .assert()
            .failure()
            .get_output()
            .stderr
            .clone();

    assert!(String::from_utf8_lossy(&stderr).contains("must not overlap"));
    assert!(!archive_file.exists());
    Ok(())
}

#[test]
fn download_archive_rejects_archive_file_inside_keep_both_output_root() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let archive_file = temp.path().join("archive.json");
    let keep_both_archive_file = output_dir.join("Mock video (2)").join("archive.json");
    mock_minimal_download(&server);

    archive_download_command(&credential_file, &server, &output_dir, &archive_file, None)?
        .assert()
        .success();

    let stderr = archive_download_command(
        &credential_file,
        &server,
        &output_dir,
        &keep_both_archive_file,
        Some("keep-both"),
    )?
    .assert()
    .failure()
    .get_output()
    .stderr
    .clone();

    assert!(String::from_utf8_lossy(&stderr).contains("must not overlap"));
    assert!(!keep_both_archive_file.exists());
    Ok(())
}

#[cfg(unix)]
#[test]
#[allow(clippy::too_many_lines)]
fn download_json_mux_format_selection_keeps_stdout_valid() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output_dir = temp.path().join("downloads");
    let ffmpeg = write_fake_ffmpeg(
        temp.path(),
        "printf 'mux noise\\n'\nlast=\nfor arg do last=$arg; done\nprintf 'muxed' > \"$last\"\nexit 0",
    )?;
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url()),
                        "size": 5
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": format!("{}/audio.m4s", server.base_url()),
                        "base_url": format!("{}/audio.m4s", server.base_url()),
                        "size": 5
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio.m4s");
        then.status(200).body("audio");
    });

    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--ffmpeg")
        .arg(&ffmpeg)
        .arg("--mux-format")
        .arg("mkv")
        .arg("--no-danmaku")
        .arg("--json");
    let output = command.assert().success().get_output().stdout.clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(
        json["entries"][0]["files"].as_array().map(Vec::len),
        Some(2)
    );
    assert!(
        json["entries"][0]["mux"]["output_path"]
            .as_str()
            .is_some_and(|path| path.ends_with("Main.mkv"))
    );

    let default_output_dir = temp.path().join("default-downloads");
    let default_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(default_output_dir)
        .arg("--ffmpeg")
        .arg(&ffmpeg)
        .arg("--no-danmaku")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let default_json: Value = serde_json::from_slice(&default_output)?;
    assert!(
        default_json["entries"][0]["mux"]["output_path"]
            .as_str()
            .is_some_and(|path| path.ends_with("Main.mp4"))
    );
    Ok(())
}

#[test]
fn download_mux_format_rejects_no_mux_conflict() -> anyhow::Result<()> {
    bbdown_command()?
        .arg("download")
        .arg("av170001")
        .arg("--mux-format")
        .arg("mkv")
        .arg("--no-mux")
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
    Ok(())
}

#[test]
fn download_mux_format_rejects_only_conflict() -> anyhow::Result<()> {
    bbdown_command()?
        .args([
            "download",
            "av170001",
            "--mux-format",
            "mkv",
            "--only",
            "audio",
        ])
        .assert()
        .failure()
        .stderr(predicates::str::contains("cannot be used with"));
    Ok(())
}

#[test]
fn auth_import_status_and_logout_use_local_store() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .env("BBDOWN_COOKIE", "SESSDATA=secret")
        .args(["auth", "import-cookie"])
        .assert()
        .success();

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "status"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let status: Value = serde_json::from_slice(&output)?;
    assert_eq!(status["has_cookie"], true);

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "logout"])
        .assert()
        .success();

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "status"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let status: Value = serde_json::from_slice(&output)?;
    assert_eq!(status["has_cookie"], false);
    Ok(())
}

#[test]
fn auth_profile_selection_isolates_named_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .env("BBDOWN_COOKIE", "SESSDATA=default")
        .args(["auth", "import-cookie"])
        .assert()
        .success();

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .env("BBDOWN_ACCESS_KEY", "INTL_ACCESS")
        .args(["auth", "import-access-key"])
        .assert()
        .success();

    let default_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "status"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let default_status: Value = serde_json::from_slice(&default_output)?;
    assert_eq!(default_status["has_cookie"], true);
    assert_eq!(default_status["has_access_key"], false);

    let intl_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args(["auth", "status"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let intl_status: Value = serde_json::from_slice(&intl_output)?;
    assert_eq!(intl_status["has_cookie"], false);
    assert_eq!(intl_status["has_access_key"], true);

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args(["auth", "logout"])
        .assert()
        .success();

    assert_eq!(
        CredentialStore::new(credential_file.clone())
            .load()?
            .cookie
            .as_deref(),
        Some("SESSDATA=default")
    );
    assert!(
        CredentialStore::new(credential_file)
            .load_profile("intl")?
            .is_empty()
    );
    Ok(())
}

#[test]
fn info_json_uses_selected_credential_profile() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let store = CredentialStore::new(credential_file.clone());
    store.save(&Credentials {
        cookie: Some("SESSDATA=default".to_owned()),
        access_key: None,
        tv_access_key: None,
    })?;
    store.save_profile(
        "web",
        &Credentials {
            cookie: Some("SESSDATA=WEB_COOKIE".to_owned()),
            access_key: None,
            tv_access_key: None,
        },
    )?;
    mock_watch_later_collection(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("web")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("info")
        .arg("watch-later")
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&output)?;
    assert_eq!(json["collection"]["collection"]["kind"], "watch_later");
    assert_eq!(
        json["collection"]["selected_items"][0]["title"],
        "Watch later video"
    );
    Ok(())
}

#[test]
fn auth_health_reports_redacted_credential_probe_statuses() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone()).save(
        &Credentials::default()
            .with_cookie("SESSDATA=COOKIE_SECRET")
            .with_access_key("ACCESS_SECRET")
            .with_tv_access_key("TV_SECRET"),
    )?;
    let cookie_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/nav")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "isLogin": true,
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    });
    let access_key_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/oauth2/info")
            .query_param("access_key", "ACCESS_SECRET")
            .query_param("appkey", "7d089525d3611b1c")
            .query_param("mobi_app", "bstar_a")
            .query_param_exists("ts")
            .query_param_exists("sign")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"mid": 1}
        }));
    });
    let tv_access_key_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/oauth2/info")
            .query_param("access_key", "TV_SECRET")
            .query_param("appkey", "4409e2ce8ffd12b8")
            .query_param("mobi_app", "android_tv_yst")
            .query_param_exists("ts")
            .query_param_exists("sign")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": "TV_SECRET expired"
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "health", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;

    assert_eq!(report["credentials"]["has_cookie"], true);
    assert_eq!(report["credentials"]["has_access_key"], true);
    assert_eq!(report["credentials"]["has_tv_access_key"], true);
    assert_eq!(report["probes"][0]["kind"], "cookie");
    assert_eq!(report["probes"][0]["scope"], "web_cookie");
    assert_eq!(report["probes"][0]["status"], "valid");
    assert_eq!(report["probes"][1]["kind"], "access_key");
    assert_eq!(report["probes"][1]["scope"], "intl_bstar");
    assert_eq!(report["probes"][1]["status"], "valid");
    assert_eq!(report["probes"][2]["kind"], "tv_access_key");
    assert_eq!(report["probes"][2]["scope"], "tv");
    assert_eq!(report["probes"][2]["status"], "rejected");
    assert_eq!(report["probes"][2]["api_code"], -101);
    let output_text = String::from_utf8(output)?;
    for secret in ["COOKIE_SECRET", "ACCESS_SECRET", "TV_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    cookie_mock.assert_calls(1);
    access_key_mock.assert_calls(1);
    tv_access_key_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_status_profiles_reports_default_selected_and_lifecycle_guidance() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_acquired_at_unix_millis(1),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_expires_at_unix_millis(1)
            .with_refresh_token_present(true),
    )?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args([
            "auth",
            "status",
            "--profiles",
            "--all-profiles",
            "--stale-after-seconds",
            "1",
            "--expiring-within-seconds",
            "1",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output_text = String::from_utf8(output.clone())?;
    let report: Value = serde_json::from_slice(&output)?;
    let profile_reports = report["profiles"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing profiles array"))?;
    let default = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "default")
        .ok_or_else(|| anyhow::anyhow!("missing default profile"))?;
    let intl = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "intl")
        .ok_or_else(|| anyhow::anyhow!("missing intl profile"))?;

    assert_eq!(report["selected_profile"], "intl");
    assert_eq!(default["is_default_profile"], true);
    assert_eq!(default["is_selected_profile"], false);
    assert_eq!(default["status"], "stale");
    assert_eq!(intl["is_default_profile"], false);
    assert_eq!(intl["is_selected_profile"], true);
    assert_eq!(intl["status"], "expired");
    assert!(default["guidance"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item.as_str()
                .is_some_and(|text| text.contains("cookie lifecycle metadata is stale"))
        })
    }));
    assert!(intl["guidance"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item.as_str().is_some_and(|text| {
                text.contains("access_key lifecycle metadata is expired")
                    && text.contains("auth login-access-key")
            })
        })
    }));
    for secret in ["COOKIE_SECRET", "ACCESS_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    Ok(())
}

#[test]
fn auth_status_all_profiles_includes_selected_empty_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args(["auth", "status", "--profiles", "--all-profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;
    let profile_reports = report["profiles"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing profiles array"))?;
    let selected = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "intl")
        .ok_or_else(|| anyhow::anyhow!("missing selected profile"))?;

    assert_eq!(report["selected_profile"], "intl");
    assert_eq!(selected["is_default_profile"], false);
    assert_eq!(selected["is_selected_profile"], true);
    assert_eq!(selected["credentials"]["has_cookie"], false);
    assert_eq!(selected["credentials"]["has_access_key"], false);
    assert_eq!(selected["credentials"]["has_tv_access_key"], false);
    assert_eq!(selected["status"], "missing");
    Ok(())
}

#[test]
fn auth_switch_persists_default_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials {
            cookie: Some("SESSDATA=default".to_owned()),
            access_key: None,
            tv_access_key: None,
        },
    )?;
    profiles.set_profile(
        "intl",
        Credentials {
            cookie: None,
            access_key: Some("ACCESS_TOKEN".to_owned()),
            tv_access_key: None,
        },
    )?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "switch", "intl", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let switch_report: Value = serde_json::from_slice(&output)?;
    assert_eq!(switch_report["previous_default_profile"], "default");
    assert_eq!(switch_report["selected_profile"], "intl");

    let stored = CredentialStore::new(credential_file.clone()).load_profiles()?;
    assert_eq!(stored.default_profile, "intl");
    assert_eq!(
        stored.default_credentials().access_key.as_deref(),
        Some("ACCESS_TOKEN")
    );

    let status_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "status", "--profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let status: Value = serde_json::from_slice(&status_output)?;
    assert_eq!(status["selected_profile"], "intl");
    assert_eq!(status["profiles"][0]["profile"], "intl");
    assert_eq!(status["profiles"][0]["is_default_profile"], true);
    assert_eq!(status["profiles"][0]["is_selected_profile"], true);
    Ok(())
}

#[test]
fn auth_switch_rejects_missing_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials {
            cookie: Some("SESSDATA=default".to_owned()),
            access_key: None,
            tv_access_key: None,
        },
    )?;
    CredentialStore::new(credential_file.clone()).save_profiles(&profiles)?;

    bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "switch", "missing"])
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "credential profile \"missing\" does not exist",
        ));

    let stored = CredentialStore::new(credential_file).load_profiles()?;
    assert_eq!(stored.default_profile, "default");
    Ok(())
}

#[test]
fn auth_switch_allows_empty_current_default_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "switch", "default", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let switch_report: Value = serde_json::from_slice(&output)?;
    assert_eq!(switch_report["previous_default_profile"], "default");
    assert_eq!(switch_report["selected_profile"], "default");
    assert!(!credential_file.exists());
    Ok(())
}

#[test]
fn credential_profile_arg_overrides_persistent_auth_switch() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials {
            cookie: Some("SESSDATA=default".to_owned()),
            access_key: None,
            tv_access_key: None,
        },
    )?;
    profiles.set_profile(
        "intl",
        Credentials {
            cookie: None,
            access_key: Some("ACCESS_TOKEN".to_owned()),
            tv_access_key: None,
        },
    )?;
    profiles.set_default_profile("intl")?;
    CredentialStore::new(credential_file).save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(temp.path().join("credentials.json"))
        .arg("--credential-profile")
        .arg("default")
        .args(["auth", "status", "--profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let status: Value = serde_json::from_slice(&output)?;
    assert_eq!(status["selected_profile"], "default");
    assert_eq!(status["profiles"][0]["profile"], "default");
    assert_eq!(status["profiles"][0]["is_default_profile"], false);
    assert_eq!(status["profiles"][0]["is_selected_profile"], true);
    Ok(())
}

#[test]
fn auth_health_all_profiles_reports_profile_summaries_and_guidance() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_checked_at_unix_millis(9_000_000_000_000),
    )?;

    let cookie_mock = mock_valid_cookie_health(&server);
    let access_key_mock = mock_rejected_access_key_health(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--api-base")
        .arg(server.base_url())
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "health", "--json", "--all-profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output_text = String::from_utf8(output.clone())?;
    let report: Value = serde_json::from_slice(&output)?;
    let profile_reports = report["profiles"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing profiles array"))?;
    let default = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "default")
        .ok_or_else(|| anyhow::anyhow!("missing default profile"))?;
    let intl = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "intl")
        .ok_or_else(|| anyhow::anyhow!("missing intl profile"))?;

    assert_eq!(report["selected_profile"], "intl");
    assert_eq!(default["health_summary"]["status"], "degraded");
    assert_eq!(intl["health_summary"]["status"], "rejected");
    assert_eq!(intl["health"]["probes"][1]["status"], "rejected");
    assert!(intl["guidance"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item.as_str().is_some_and(|text| {
                text.contains("access_key was rejected by Bilibili for intl/bstar")
                    && text.contains("auth login-access-key")
            })
        })
    }));
    for secret in ["COOKIE_SECRET", "ACCESS_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    cookie_mock.assert_calls(1);
    access_key_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_health_all_profiles_includes_selected_empty_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args(["auth", "health", "--json", "--all-profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let report: Value = serde_json::from_slice(&output)?;
    let profile_reports = report["profiles"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("missing profiles array"))?;
    let selected = profile_reports
        .iter()
        .find(|entry| entry["profile"] == "intl")
        .ok_or_else(|| anyhow::anyhow!("missing selected profile"))?;

    assert_eq!(report["selected_profile"], "intl");
    assert_eq!(selected["is_default_profile"], false);
    assert_eq!(selected["is_selected_profile"], true);
    assert_eq!(selected["lifecycle"]["status"], "missing");
    assert_eq!(selected["health_summary"]["status"], "missing");
    assert_eq!(selected["health_summary"]["missing_count"], 3);
    assert_eq!(selected["health"]["credentials"]["has_cookie"], false);
    assert_eq!(selected["health"]["credentials"]["has_access_key"], false);
    assert_eq!(
        selected["health"]["credentials"]["has_tv_access_key"],
        false
    );
    Ok(())
}

#[test]
fn auth_health_all_profiles_escapes_control_characters_in_human_profile_names() -> anyhow::Result<()>
{
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let profile_name = "bad\n\u{1b}[31m";
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = CredentialProfiles::default();
    profiles.set_default_profile(profile_name)?;
    profiles.set_profile(
        profile_name,
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut profile_metadata = CredentialProfileMetadata::default();
    profile_metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
    );
    profiles.set_profile_metadata(profile_name, profile_metadata)?;
    store.save_profiles(&profiles)?;

    let cookie_mock = mock_valid_cookie_health(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .args(["auth", "health", "--all-profiles"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output_text = String::from_utf8(output)?;

    assert!(output_text.contains(r#"profile "bad\n\u{1b}[31m" (default, selected):"#));
    assert!(!output_text.contains(profile_name));
    cookie_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_health_escapes_control_characters_in_human_probe_messages() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone())
        .save(&Credentials::default().with_access_key("ACCESS_SECRET"))?;
    let message = "expired\n\u{1b}[31m";
    let access_key_mock = mock_rejected_access_key_health_with_message(&server, message);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .args(["auth", "health"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output_text = String::from_utf8(output)?;

    assert!(output_text.contains(r#"- "expired\n\u{1b}[31m""#));
    assert!(!output_text.contains(message));
    access_key_mock.assert_calls(1);
    Ok(())
}

fn save_lifecycle_cli_profiles(
    credential_file: &Path,
    cookie_metadata: CredentialLifecycleMetadata,
    access_key_metadata: CredentialLifecycleMetadata,
) -> anyhow::Result<()> {
    save_lifecycle_cli_profiles_with_optional_access_key_secret(
        credential_file,
        cookie_metadata,
        access_key_metadata,
        None,
    )
}

fn save_lifecycle_cli_profiles_with_access_key_secret(
    credential_file: &Path,
    cookie_metadata: CredentialLifecycleMetadata,
    access_key_metadata: CredentialLifecycleMetadata,
    access_key_provider: AccessKeyProvider,
    access_key_secret: AccessKeyProviderSecret,
) -> anyhow::Result<()> {
    save_lifecycle_cli_profiles_with_optional_access_key_secret(
        credential_file,
        cookie_metadata,
        access_key_metadata,
        Some((access_key_provider, access_key_secret)),
    )
}

fn save_lifecycle_cli_profiles_with_optional_access_key_secret(
    credential_file: &Path,
    cookie_metadata: CredentialLifecycleMetadata,
    access_key_metadata: CredentialLifecycleMetadata,
    access_key_secret: Option<(AccessKeyProvider, AccessKeyProviderSecret)>,
) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=COOKIE_SECRET"),
    )?;
    let mut default_metadata = CredentialProfileMetadata::default();
    default_metadata.set_credential(CredentialKind::Cookie, cookie_metadata);
    profiles.set_profile_metadata("default", default_metadata)?;
    profiles.set_profile(
        "intl",
        Credentials::default().with_access_key("ACCESS_SECRET"),
    )?;
    let mut intl_metadata = CredentialProfileMetadata::default();
    intl_metadata.set_credential(CredentialKind::AccessKey, access_key_metadata);
    profiles.set_profile_metadata("intl", intl_metadata)?;
    if let Some((provider, secret)) = access_key_secret {
        let mut intl_secrets = CredentialProfileSecrets::default();
        intl_secrets.set_access_key_provider(provider, secret);
        profiles.set_profile_secrets("intl", intl_secrets)?;
    }
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_search_proxy_access_key_profile(
    credential_file: &Path,
    access_key: &str,
    refresh_token: &str,
) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile("default", Credentials::default())?;
    profiles.set_profile(
        "intl",
        Credentials::default().with_access_key(access_key.to_owned()),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_access_key_provider(
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token(refresh_token.to_owned())
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    );
    profiles.set_profile_secrets("intl", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_lifecycle_cli_profile_with_cookie_and_access_key_secret(
    credential_file: &Path,
    cookie_metadata: CredentialLifecycleMetadata,
    access_key_metadata: CredentialLifecycleMetadata,
    access_key_provider: AccessKeyProvider,
    access_key_secret: AccessKeyProviderSecret,
) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "intl",
        Credentials::default()
            .with_cookie("SESSDATA=COOKIE_SECRET")
            .with_access_key("ACCESS_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(CredentialKind::Cookie, cookie_metadata);
    metadata.set_credential(CredentialKind::AccessKey, access_key_metadata);
    profiles.set_profile_metadata("intl", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_access_key_provider(access_key_provider, access_key_secret);
    profiles.set_profile_secrets("intl", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_refreshable_cookie_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=old;bili_jct=OLD_CSRF"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_acquired_at_unix_millis(1_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_cookie(CredentialRefreshSecret::default().with_refresh_token("OLD_COOKIE_REFRESH"));
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_newer_cookie_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=newer;bili_jct=NEWER_CSRF"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_acquired_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets
        .set_cookie(CredentialRefreshSecret::default().with_refresh_token("NEWER_COOKIE_REFRESH"));
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_cookie_profile_without_refresh_secret(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_cookie("SESSDATA=old;bili_jct=OLD_CSRF"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::Cookie,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::WebQrLogin)
            .with_acquired_at_unix_millis(1_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_refreshable_tv_access_key_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_tv_access_key("OLD_TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets
        .set_tv_access_key(CredentialRefreshSecret::default().with_refresh_token("OLD_TV_REFRESH"));
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_fresh_refreshable_tv_access_key_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_tv_access_key("OLD_TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets
        .set_tv_access_key(CredentialRefreshSecret::default().with_refresh_token("OLD_TV_REFRESH"));
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_newer_tv_access_key_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_tv_access_key("NEWER_TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_acquired_at_unix_millis(2_000)
            .with_expires_at_unix_millis(3_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_tv_access_key(
        CredentialRefreshSecret::default().with_refresh_token("NEWER_TV_REFRESH"),
    );
    profiles.set_profile_secrets("default", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_tv_access_key_profile_without_refresh_secret(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "default",
        Credentials::default().with_tv_access_key("OLD_TV_ACCESS"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::TvAccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::TvQrLogin)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("default", metadata)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

struct WebCookieRefreshMocks<'a> {
    info: httpmock::Mock<'a>,
    correspond: httpmock::Mock<'a>,
    refresh: httpmock::Mock<'a>,
    confirm: httpmock::Mock<'a>,
}

impl WebCookieRefreshMocks<'_> {
    fn assert_called_once(&self) {
        self.info.assert_calls(1);
        self.correspond.assert_calls(1);
        self.refresh.assert_calls(1);
        self.confirm.assert_calls(1);
    }
}

fn mock_web_cookie_refresh(server: &MockServer) -> WebCookieRefreshMocks<'_> {
    let info = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/cookie/info")
            .query_param("csrf", "OLD_CSRF")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh": true, "timestamp": 1_710_000_000_000_u64}
        }));
    });
    let correspond = server.mock(|when, then| {
        when.method(GET)
            .path_matches(r"^/correspond/1/[0-9a-f]{256}$")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200)
            .body(r#"<html><div id="1-name">REFRESH_CSRF</div></html>"#);
    });
    let refresh = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-login/web/cookie/refresh")
            .form_urlencoded_tuple("csrf", "OLD_CSRF")
            .form_urlencoded_tuple("refresh_csrf", "REFRESH_CSRF")
            .form_urlencoded_tuple("refresh_token", "OLD_COOKIE_REFRESH")
            .form_urlencoded_tuple("source", "main_web")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200)
            .header("Set-Cookie", "SESSDATA=new; Path=/; Domain=.bilibili.com")
            .header(
                "Set-Cookie",
                "bili_jct=NEW_CSRF; Path=/; Domain=.bilibili.com",
            )
            .json_body_obj(&serde_json::json!({
                "code": 0,
                "data": {"refresh_token": "NEW_COOKIE_REFRESH"}
            }));
    });
    let confirm = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-login/web/confirm/refresh")
            .form_urlencoded_tuple("csrf", "NEW_CSRF")
            .form_urlencoded_tuple("refresh_token", "OLD_COOKIE_REFRESH")
            .header("cookie", "SESSDATA=new;bili_jct=NEW_CSRF");
        then.status(200)
            .json_body_obj(&serde_json::json!({"code": 0}));
    });

    WebCookieRefreshMocks {
        info,
        correspond,
        refresh,
        confirm,
    }
}

fn mock_valid_cookie_health(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/nav")
            .header("cookie", "SESSDATA=COOKIE_SECRET");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "isLogin": true,
                "wbi_img": {
                    "img_url": "https://i0.hdslb.com/bfs/wbi/0123456789abcdef0123456789abcdef.png",
                    "sub_url": "https://i0.hdslb.com/bfs/wbi/fedcba9876543210fedcba9876543210.png"
                }
            }
        }));
    })
}

fn mock_rejected_access_key_health(server: &MockServer) -> httpmock::Mock<'_> {
    mock_rejected_access_key_health_with_message(server, "access key expired")
}

fn mock_rejected_access_key_health_with_message<'a>(
    server: &'a MockServer,
    message: &str,
) -> httpmock::Mock<'a> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/oauth2/info")
            .query_param("access_key", "ACCESS_SECRET")
            .query_param("appkey", "7d089525d3611b1c")
            .query_param("mobi_app", "bstar_a")
            .query_param_exists("ts")
            .query_param_exists("sign")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -101,
            "message": message
        }));
    })
}

#[test]
fn auth_qr_login_web_and_tv_use_local_store() -> anyhow::Result<()> {
    let web_server = MockServer::start();
    let tv_server = MockServer::start();
    let unused_passport_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    mock_web_qr_login(&web_server);
    mock_tv_qr_login(&tv_server);

    let output = run_web_qr_login(&credential_file, &web_server)?;
    let events = json_lines(&output)?;
    assert_eq!(events[0]["event"], "ticket");
    assert_eq!(
        events[0]["url"],
        "https://passport.example/scan?qrcode_key=WEBKEY"
    );
    assert_eq!(
        events[0]["qr_payload"],
        "https://passport.example/scan?qrcode_key=WEBKEY"
    );
    assert_eq!(events[1]["event"], "saved");
    assert_eq!(events[1]["saved"]["has_cookie"], true);
    assert_eq!(events[1]["saved"]["has_access_key"], false);
    assert!(!String::from_utf8_lossy(&output).contains("sess"));

    let output = run_tv_qr_login(&credential_file, &unused_passport_server, &tv_server)?;
    let events = json_lines(&output)?;
    assert_eq!(events[0]["event"], "ticket");
    assert_eq!(events[0]["url"], "https://tv.example/scan");
    assert_eq!(events[0]["qr_payload"], "https://tv.example/scan");
    assert_eq!(events[1]["event"], "saved");
    assert_eq!(events[1]["saved"]["has_cookie"], true);
    assert_eq!(events[1]["saved"]["has_access_key"], false);
    assert_eq!(events[1]["saved"]["has_tv_access_key"], true);
    assert!(!String::from_utf8_lossy(&output).contains("ACCESS"));
    let store = CredentialStore::new(credential_file);
    let saved = store.load()?;
    assert_eq!(saved.access_key, None);
    assert_eq!(saved.tv_access_key.as_deref(), Some("ACCESS"));
    let profiles = store.load_profiles()?;
    let metadata = profiles.profile_metadata("default")?;
    let cookie_metadata = metadata
        .credential(CredentialKind::Cookie)
        .ok_or_else(|| anyhow::anyhow!("missing cookie lifecycle metadata"))?;
    assert_eq!(
        cookie_metadata.source,
        Some(CredentialLifecycleSource::WebQrLogin)
    );
    assert!(cookie_metadata.acquired_at_unix_millis.is_some());
    assert_eq!(cookie_metadata.expires_at_unix_millis, None);
    assert_eq!(cookie_metadata.refresh_token_present, Some(true));
    let tv_metadata = metadata
        .credential(CredentialKind::TvAccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing TV lifecycle metadata"))?;
    assert_eq!(
        tv_metadata.source,
        Some(CredentialLifecycleSource::TvQrLogin)
    );
    assert!(tv_metadata.acquired_at_unix_millis.is_some());
    assert_eq!(tv_metadata.refresh_token_present, Some(true));
    let tv_acquired_at = tv_metadata
        .acquired_at_unix_millis
        .ok_or_else(|| anyhow::anyhow!("missing TV acquired_at metadata"))?;
    assert_eq!(
        tv_metadata.expires_at_unix_millis,
        Some(tv_acquired_at + 7_200_000)
    );
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .cookie()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("WEB_REFRESH")
    );
    assert_eq!(
        secrets
            .tv_access_key()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("TV_REFRESH")
    );
    Ok(())
}

#[test]
fn auth_renew_web_refreshes_cookie_secret() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_cookie_profile(&credential_file)?;
    let refresh_mocks = mock_web_cookie_refresh(&server);

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--web-base")
        .arg(server.base_url())
        .args(["auth", "renew-web", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["kind"], "cookie");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "ready"
    );
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refreshed");
    assert_eq!(events[1]["kind"], "cookie");
    assert_eq!(events[2]["event"], "saved");
    assert_eq!(events[2]["saved"]["has_cookie"], true);
    let output_text = String::from_utf8(output)?;
    for secret in [
        "SESSDATA=old",
        "OLD_CSRF",
        "OLD_COOKIE_REFRESH",
        "NEW_COOKIE_REFRESH",
    ] {
        assert!(!output_text.contains(secret));
    }
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    let saved = profiles.profile("default")?;
    assert_eq!(
        saved.cookie.as_deref(),
        Some("SESSDATA=new;bili_jct=NEW_CSRF")
    );
    let metadata = profiles.profile_metadata("default")?;
    let cookie_metadata = metadata
        .credential(CredentialKind::Cookie)
        .ok_or_else(|| anyhow::anyhow!("missing refreshed cookie metadata"))?;
    assert_eq!(cookie_metadata.refresh_token_present, Some(true));
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .cookie()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("NEW_COOKIE_REFRESH")
    );
    refresh_mocks.assert_called_once();
    Ok(())
}

#[test]
fn auth_renew_web_marks_checked_when_cookie_refresh_is_not_needed() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_cookie_profile(&credential_file)?;
    let info_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/cookie/info")
            .query_param("csrf", "OLD_CSRF")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh": false, "timestamp": 1_710_000_000_000_u64}
        }));
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-login/web/cookie/refresh");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh_token": "UNUSED"}
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--web-base")
        .arg(server.base_url())
        .args(["auth", "renew-web", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_not_needed");
    assert_eq!(events[1]["kind"], "cookie");
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    let saved = profiles.profile("default")?;
    assert_eq!(
        saved.cookie.as_deref(),
        Some("SESSDATA=old;bili_jct=OLD_CSRF")
    );
    let metadata = profiles.profile_metadata("default")?;
    let cookie_metadata = metadata
        .credential(CredentialKind::Cookie)
        .ok_or_else(|| anyhow::anyhow!("missing cookie metadata"))?;
    assert_eq!(cookie_metadata.acquired_at_unix_millis, Some(1_000));
    assert!(cookie_metadata.checked_at_unix_millis.is_some());
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .cookie()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("OLD_COOKIE_REFRESH")
    );
    info_mock.assert_calls(1);
    refresh_mock.assert_calls(0);
    Ok(())
}

#[test]
fn auth_renew_web_fails_when_refresh_secret_is_missing() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_cookie_profile_without_refresh_secret(&credential_file)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "renew-web", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["kind"], "cookie");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "metadata_only_refresh_token"
    );
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_failed");
    assert_eq!(events[1]["kind"], "cookie");
    assert_eq!(
        events[1]["message"],
        "automatic refresh secret is unavailable for the selected profile"
    );
    let output_text = String::from_utf8(output)?;
    for secret in ["SESSDATA=old", "OLD_CSRF"] {
        assert!(!output_text.contains(secret));
    }
    Ok(())
}

#[test]
fn auth_renew_web_fails_when_cookie_refresh_request_fails() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_cookie_profile(&credential_file)?;
    let info_mock = server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/cookie/info")
            .query_param("csrf", "OLD_CSRF")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"refresh": true, "timestamp": 1_710_000_000_000_u64}
        }));
    });
    let correspond_mock = server.mock(|when, then| {
        when.method(GET)
            .path_matches(r"^/correspond/1/[0-9a-f]{256}$")
            .header("cookie", "SESSDATA=old;bili_jct=OLD_CSRF");
        then.status(200)
            .body(r#"<html><div id="1-name">REFRESH_CSRF</div></html>"#);
    });
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-login/web/cookie/refresh")
            .form_urlencoded_tuple("refresh_token", "OLD_COOKIE_REFRESH");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -400,
            "message": "bad OLD_CSRF SESSDATA=old OLD_COOKIE_REFRESH",
            "data": null
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--web-base")
        .arg(server.base_url())
        .args(["auth", "renew-web", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_failed");
    assert_eq!(events[1]["kind"], "cookie");
    assert_eq!(
        events[1]["message"],
        "API returned code -400: bad <redacted> <redacted> <redacted>"
    );
    let output_text = String::from_utf8(output)?;
    for secret in ["OLD_COOKIE_REFRESH", "SESSDATA=old", "OLD_CSRF"] {
        assert!(!output_text.contains(secret));
    }
    info_mock.assert_calls(1);
    correspond_mock.assert_calls(1);
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_renew_web_fails_when_profile_changes_before_save() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let server_url = format!("http://{}", listener.local_addr()?);
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_cookie_profile(&credential_file)?;
    let thread_credential_file = credential_file.clone();
    let server_handle = thread::spawn(move || -> anyhow::Result<()> {
        for step in 0..4 {
            let (mut stream, _) = listener.accept()?;
            let mut buffer = [0_u8; 8192];
            let request_len = stream.read(&mut buffer)?;
            let request = String::from_utf8_lossy(&buffer[..request_len]);
            let (body, headers) = if step == 0
                && request.starts_with("GET /x/passport-login/web/cookie/info?")
            {
                (
                    r#"{"code":0,"data":{"refresh":true,"timestamp":1710000000000}}"#,
                    String::new(),
                )
            } else if step == 1 && request.starts_with("GET /correspond/1/") {
                (
                    r#"<html><div id="1-name">REFRESH_CSRF</div></html>"#,
                    String::new(),
                )
            } else if step == 2 && request.starts_with("POST /x/passport-login/web/cookie/refresh ")
            {
                save_newer_cookie_profile(&thread_credential_file)?;
                (
                    r#"{"code":0,"data":{"refresh_token":"NEW_COOKIE_REFRESH"}}"#,
                    concat!(
                        "Set-Cookie: SESSDATA=new; Path=/; Domain=.bilibili.com\r\n",
                        "Set-Cookie: bili_jct=NEW_CSRF; Path=/; Domain=.bilibili.com\r\n"
                    )
                    .to_owned(),
                )
            } else if step == 3
                && request.starts_with("POST /x/passport-login/web/confirm/refresh ")
            {
                (r#"{"code":0}"#, String::new())
            } else {
                anyhow::bail!("unexpected web refresh request at step {step}: {request}");
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
                headers,
                body.len(),
                body
            )?;
        }
        Ok(())
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server_url.clone())
        .arg("--web-base")
        .arg(server_url)
        .args(["auth", "renew-web", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    server_handle
        .join()
        .map_err(|_| anyhow::anyhow!("web refresh mock server thread panicked"))??;
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_skipped");
    assert_eq!(events[1]["kind"], "cookie");
    assert_eq!(events[1]["reason"], "profile_changed");
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    assert_eq!(
        profiles.profile("default")?.cookie.as_deref(),
        Some("SESSDATA=newer;bili_jct=NEWER_CSRF")
    );
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .cookie()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("NEWER_COOKIE_REFRESH")
    );
    Ok(())
}

#[test]
fn auth_renew_tv_refreshes_tv_access_key_secret() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("access_token", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["kind"], "tv_access_key");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "ready"
    );
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refreshed");
    assert_eq!(events[1]["kind"], "tv_access_key");
    assert_eq!(events[2]["event"], "saved");
    assert_eq!(events[2]["saved"]["has_tv_access_key"], true);
    let output_text = String::from_utf8(output)?;
    for secret in [
        "OLD_TV_ACCESS",
        "OLD_TV_REFRESH",
        "NEW_TV_ACCESS",
        "NEW_TV_REFRESH",
    ] {
        assert!(!output_text.contains(secret));
    }
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    let saved = profiles.profile("default")?;
    assert_eq!(saved.tv_access_key.as_deref(), Some("NEW_TV_ACCESS"));
    let metadata = profiles.profile_metadata("default")?;
    let tv_metadata = metadata
        .credential(CredentialKind::TvAccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing refreshed TV metadata"))?;
    assert_eq!(tv_metadata.refresh_token_present, Some(true));
    assert!(tv_metadata.expires_at_unix_millis.is_some());
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .tv_access_key()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("NEW_TV_REFRESH")
    );
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_renew_tv_uses_passport_base_when_tv_base_is_implicit() -> anyhow::Result<()> {
    let passport_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let refresh_mock = passport_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("access_token", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(passport_server.base_url())
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[1]["event"], "refreshed");
    assert_eq!(events[2]["event"], "saved");
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_renew_tv_uses_tv_passport_base_for_refresh() -> anyhow::Result<()> {
    let passport_server = MockServer::start();
    let tv_passport_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let wrong_base_mock = passport_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token");
        then.status(500);
    });
    let refresh_mock = tv_passport_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("access_token", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "NEW_TV_ACCESS",
                    "refresh_token": "NEW_TV_REFRESH",
                    "expires_in": 60
                }
            }
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(passport_server.base_url())
        .arg("--tv-passport-base")
        .arg(tv_passport_server.base_url())
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[1]["event"], "refreshed");
    assert_eq!(events[2]["event"], "saved");
    refresh_mock.assert_calls(1);
    wrong_base_mock.assert_calls(0);
    Ok(())
}

#[test]
fn auth_renew_tv_fails_when_profile_changes_before_save() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let server_url = format!("http://{}", listener.local_addr()?);
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let thread_credential_file = credential_file.clone();
    let server_handle = thread::spawn(move || -> anyhow::Result<()> {
        let (mut stream, _) = listener.accept()?;
        let mut buffer = [0_u8; 4096];
        let request_len = stream.read(&mut buffer)?;
        let request = String::from_utf8_lossy(&buffer[..request_len]);
        if !request.starts_with("POST /x/passport-tv-login/oauth2/refresh_token ") {
            anyhow::bail!("unexpected request: {request}");
        }
        save_newer_tv_access_key_profile(&thread_credential_file)?;
        let body = r#"{"code":0,"data":{"token_info":{"access_token":"NEW_TV_ACCESS","refresh_token":"NEW_TV_REFRESH","expires_in":60}}}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )?;
        Ok(())
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--tv-passport-base")
        .arg(server_url)
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    server_handle
        .join()
        .map_err(|_| anyhow::anyhow!("refresh mock server thread panicked"))??;
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_skipped");
    assert_eq!(events[1]["kind"], "tv_access_key");
    assert_eq!(events[1]["reason"], "profile_changed");
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    assert_eq!(
        profiles.profile("default")?.tv_access_key.as_deref(),
        Some("NEWER_TV_ACCESS")
    );
    let secrets = profiles.profile_secrets("default")?;
    assert_eq!(
        secrets
            .tv_access_key()
            .and_then(|secret| secret.refresh_token.as_deref()),
        Some("NEWER_TV_REFRESH")
    );
    Ok(())
}

#[test]
fn auth_renew_tv_fails_when_refresh_secret_is_missing() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_tv_access_key_profile_without_refresh_secret(&credential_file)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["kind"], "tv_access_key");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "metadata_only_refresh_token"
    );
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_failed");
    assert_eq!(events[1]["kind"], "tv_access_key");
    assert_eq!(
        events[1]["message"],
        "automatic refresh secret is unavailable for the selected profile"
    );
    let output_text = String::from_utf8(output)?;
    assert!(!output_text.contains("OLD_TV_ACCESS"));
    Ok(())
}

#[test]
fn auth_renew_tv_fails_when_refresh_request_fails() -> anyhow::Result<()> {
    let server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_refreshable_tv_access_key_profile(&credential_file)?;
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("access_token", "OLD_TV_ACCESS")
            .form_urlencoded_tuple("refresh_token", "OLD_TV_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -400,
            "message": "bad OLD_TV_ACCESS OLD_TV_REFRESH",
            "data": null
        }));
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "renew-tv", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "refresh");
    assert_eq!(events[1]["event"], "refresh_failed");
    assert_eq!(events[1]["kind"], "tv_access_key");
    assert_eq!(
        events[1]["message"],
        "API returned code -400: bad <redacted> <redacted>"
    );
    let output_text = String::from_utf8(output)?;
    for secret in ["OLD_TV_ACCESS", "OLD_TV_REFRESH"] {
        assert!(!output_text.contains(secret));
    }
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_login_access_key_message_saves_redacted_credentials() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args([
            "auth",
            "login-access-key",
            "--json",
            "--stdin",
            "--message-origin",
            "https://www.biliplus.com/login",
        ])
        .write_stdin(
            r#"balh-login-credentials: {"access_key":"ACCESS_SECRET","refresh_token":"REFRESH_SECRET","oauth_expires_at":1710000000}"#,
        )
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events[0]["event"], "ticket");
    assert_eq!(events[0]["kind"], "access_key");
    assert_eq!(events[0]["message_origin"], "https://www.biliplus.com");
    assert_eq!(events[0]["callback_origin"], "https://www.bilibili.com");
    assert_eq!(events[1]["event"], "saved");
    assert_eq!(events[1]["saved"]["has_cookie"], false);
    assert_eq!(events[1]["saved"]["has_access_key"], true);
    assert_eq!(events[1]["saved"]["has_tv_access_key"], false);
    let output_text = String::from_utf8(output)?;
    for secret in ["ACCESS_SECRET", "REFRESH_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    let store = CredentialStore::new(credential_file);
    let saved = store.load()?;
    assert_eq!(saved.access_key.as_deref(), Some("ACCESS_SECRET"));
    assert_eq!(saved.cookie, None);
    assert_eq!(saved.tv_access_key, None);
    let metadata = store.load_profiles()?.profile_metadata("default")?;
    let access_key_metadata = metadata
        .credential(CredentialKind::AccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing access-key lifecycle metadata"))?;
    assert_eq!(
        access_key_metadata.source,
        Some(CredentialLifecycleSource::AccessKeyLogin)
    );
    assert!(access_key_metadata.acquired_at_unix_millis.is_some());
    assert_eq!(
        access_key_metadata.expires_at_unix_millis,
        Some(1_710_000_000_000)
    );
    assert_eq!(access_key_metadata.refresh_token_present, Some(true));
    assert_eq!(
        access_key_metadata.access_key_provider,
        Some(AccessKeyProvider::BalhBiliplus)
    );
    let secrets = store.load_profiles()?.profile_secrets("default")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| anyhow::anyhow!("missing BALH/BiliPlus access-key provider secret"))?;
    assert_eq!(secret.refresh_token.as_deref(), Some("REFRESH_SECRET"));
    assert_eq!(
        secret.refresh_provider,
        Some(AccessKeyRefreshProvider::BilibiliMainOauth2)
    );
    assert_eq!(
        secret.refresh_keypair,
        Some(AccessKeyRefreshKeypair::BiliTv)
    );
    Ok(())
}

#[test]
fn auth_login_access_key_callback_url_saves_selected_profile() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    CredentialStore::new(credential_file.clone()).save(&Credentials {
        cookie: Some("SESSDATA=default".to_owned()),
        access_key: None,
        tv_access_key: None,
    })?;
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args([
            "auth",
            "login-access-key",
            "--json",
            "--stdin",
            "--callback-origin",
            "https://m.bilibili.com/watch",
        ])
        .write_stdin(
            "https://www.bilibili.com/callback?access_token=PROFILE_SECRET&refresh_token=PROFILE_REFRESH&expires_in=60",
        )
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events[0]["callback_origin"], "https://m.bilibili.com");
    assert_eq!(events[1]["saved"]["has_access_key"], true);
    let output_text = String::from_utf8(output)?;
    for secret in ["PROFILE_SECRET", "PROFILE_REFRESH"] {
        assert!(!output_text.contains(secret));
    }
    let store = CredentialStore::new(credential_file);
    assert_eq!(store.load()?.access_key, None);
    assert_eq!(store.load()?.cookie.as_deref(), Some("SESSDATA=default"));
    assert_eq!(
        store.load_profile("intl")?.access_key.as_deref(),
        Some("PROFILE_SECRET")
    );
    let metadata = store.load_profiles()?.profile_metadata("intl")?;
    let access_key_metadata = metadata
        .credential(CredentialKind::AccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing access-key lifecycle metadata"))?;
    assert_eq!(
        access_key_metadata.source,
        Some(CredentialLifecycleSource::AccessKeyLogin)
    );
    assert_eq!(access_key_metadata.refresh_token_present, Some(true));
    assert_eq!(
        access_key_metadata.access_key_provider,
        Some(AccessKeyProvider::BalhBiliplus)
    );
    let secrets = store.load_profiles()?.profile_secrets("intl")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| anyhow::anyhow!("missing BALH/BiliPlus access-key provider secret"))?;
    assert_eq!(secret.refresh_token.as_deref(), Some("PROFILE_REFRESH"));
    assert_eq!(
        secret.refresh_provider,
        Some(AccessKeyRefreshProvider::BilibiliMainOauth2)
    );
    let acquired_at = access_key_metadata
        .acquired_at_unix_millis
        .ok_or_else(|| anyhow::anyhow!("missing access-key acquired_at metadata"))?;
    assert_eq!(
        access_key_metadata.expires_at_unix_millis,
        Some(acquired_at + 60_000)
    );
    Ok(())
}

#[test]
fn auth_login_access_key_failures_do_not_save_credentials() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "login-access-key", "--json", "--stdin"])
        .write_stdin(r#"balh-login-credentials: {"refresh_token":"REFRESH_SECRET"}"#)
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let stderr = String::from_utf8(output)?;

    assert!(stderr.contains("access_key"));
    assert!(!stderr.contains("REFRESH_SECRET"));
    assert!(!credential_file.exists());
    Ok(())
}

#[test]
fn auth_renew_access_key_reports_fresh_no_action() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_acquired_at_unix_millis(9_000_000_000_000)
            .with_expires_at_unix_millis(9_000_000_060_000)
            .with_refresh_token_present(true),
    )?;
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args(["auth", "renew-access-key", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["kind"], "access_key");
    assert_eq!(events[0]["decision"]["profile"], "intl");
    assert_eq!(events[0]["decision"]["present"], true);
    assert_eq!(events[0]["decision"]["lifecycle_status"], "fresh");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "metadata_only_refresh_token"
    );
    assert_eq!(events[0]["decision"]["action"], "no_action");
    assert_eq!(events[0]["decision"]["reason"], "lifecycle_fresh");
    let output_text = String::from_utf8(output)?;
    assert!(!output_text.contains("ACCESS_SECRET"));
    Ok(())
}

#[test]
fn auth_renew_access_key_reauthorizes_and_saves_redacted_credentials() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    )?;
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args([
            "auth",
            "renew-access-key",
            "--json",
            "--stdin",
            "--message-origin",
            "https://www.biliplus.com/login",
        ])
        .write_stdin(
            r#"balh-login-credentials: {"access_key":"NEW_ACCESS_SECRET","refresh_token":"NEW_REFRESH_SECRET","expires_in":60}"#,
        )
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["lifecycle_status"], "expired");
    assert_eq!(events[0]["decision"]["action"], "reauthorize");
    assert_eq!(events[0]["decision"]["reason"], "lifecycle_expired");
    assert_eq!(events[1]["event"], "ticket");
    assert_eq!(events[1]["kind"], "access_key");
    assert_eq!(events[2]["event"], "saved");
    assert_eq!(events[2]["saved"]["has_access_key"], true);
    let output_text = String::from_utf8(output)?;
    for secret in ["ACCESS_SECRET", "NEW_ACCESS_SECRET", "NEW_REFRESH_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    let store = CredentialStore::new(credential_file);
    assert_eq!(
        store.load_profile("intl")?.access_key.as_deref(),
        Some("NEW_ACCESS_SECRET")
    );
    let metadata = store.load_profiles()?.profile_metadata("intl")?;
    let access_key_metadata = metadata
        .credential(CredentialKind::AccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing access-key lifecycle metadata"))?;
    assert_eq!(
        access_key_metadata.source,
        Some(CredentialLifecycleSource::AccessKeyLogin)
    );
    assert_eq!(access_key_metadata.refresh_token_present, Some(true));
    assert_eq!(
        access_key_metadata.access_key_provider,
        Some(AccessKeyProvider::BalhBiliplus)
    );
    assert!(access_key_metadata.acquired_at_unix_millis.is_some());
    let secrets = store.load_profiles()?.profile_secrets("intl")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| {
            anyhow::anyhow!("missing renewed BALH/BiliPlus access-key provider secret")
        })?;
    assert_eq!(secret.refresh_token.as_deref(), Some("NEW_REFRESH_SECRET"));
    Ok(())
}

#[test]
fn auth_renew_access_key_auto_refreshes_ready_provider_secret() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let server = MockServer::start();
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "refresh_token": "AUTO_REFRESH_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "renew-access-key", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_auto_refresh_events(&events);
    let output_text = String::from_utf8(output)?;
    assert_auto_refresh_output_is_redacted(&output_text);
    assert_auto_refresh_store(&credential_file)?;
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_renew_access_key_fails_when_profile_changes_before_save() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let server_url = format!("http://{}", listener.local_addr()?);
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let thread_credential_file = credential_file.clone();
    let server_handle = thread::spawn(move || -> anyhow::Result<()> {
        let (mut stream, _) = listener.accept()?;
        let mut buffer = [0_u8; 4096];
        let request_len = stream.read(&mut buffer)?;
        let request = String::from_utf8_lossy(&buffer[..request_len]);
        if !request.starts_with("POST /x/passport-tv-login/oauth2/refresh_token ") {
            anyhow::bail!("unexpected request: {request}");
        }
        save_newer_intl_access_key_profile(&thread_credential_file)?;
        let body = r#"{"code":0,"data":{"token_info":{"access_token":"AUTO_ACCESS_SECRET","refresh_token":"AUTO_REFRESH_SECRET","expires_in":60}}}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )?;
        Ok(())
    });

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--passport-base")
        .arg(&server_url)
        .arg("--tv-passport-poll-base")
        .arg(&server_url)
        .args(["auth", "renew-access-key", "--json"])
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    server_handle
        .join()
        .map_err(|_| anyhow::anyhow!("access-key refresh mock server thread panicked"))??;
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[0]["decision"]["action"], "reauthorize");
    assert_eq!(events[1]["event"], "refresh_skipped");
    assert_eq!(events[1]["kind"], "access_key");
    assert_eq!(events[1]["reason"], "profile_changed");
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    assert_eq!(
        profiles.profile("intl")?.access_key.as_deref(),
        Some("NEWER_ACCESS_SECRET")
    );
    let secrets = profiles.profile_secrets("intl")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| anyhow::anyhow!("missing newer access-key provider secret"))?;
    assert_eq!(
        secret.refresh_token.as_deref(),
        Some("NEWER_REFRESH_SECRET")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn auth_renew_access_key_stdin_fails_when_default_profile_changes_before_save() -> anyhow::Result<()>
{
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_default_intl_access_key_profiles(&credential_file)?;

    let mut command = bbdown_std_command();
    command
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "renew-access-key", "--stdin", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| anyhow::anyhow!("child stdin was not piped"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("child stdout was not piped"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("child stderr was not piped"))?;
    let (line_sender, line_receiver) = mpsc::channel();
    let stdout_reader = thread::spawn(move || -> anyhow::Result<Vec<String>> {
        let mut lines = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let line = line?;
            let _ = line_sender.send(line.clone());
            lines.push(line);
        }
        Ok(lines)
    });
    let stderr_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut output = Vec::new();
        stderr.read_to_end(&mut output)?;
        Ok(output)
    });

    let decision_line = line_receiver
        .recv_timeout(Duration::from_secs(5))
        .context("timed out waiting for access-key renewal decision")?;
    let ticket_line = line_receiver
        .recv_timeout(Duration::from_secs(5))
        .context("timed out waiting for access-key renewal ticket")?;
    let decision: Value = serde_json::from_str(&decision_line)?;
    let ticket: Value = serde_json::from_str(&ticket_line)?;

    assert_eq!(decision["event"], "decision");
    assert_eq!(decision["decision"]["profile"], "intl");
    assert_eq!(ticket["event"], "ticket");
    CredentialStore::new(credential_file.clone()).set_default_profile("main")?;
    writeln!(
        stdin,
        "access_key=PIPE_ACCESS_SECRET&refresh_token=PIPE_REFRESH_SECRET&expires_in=60"
    )?;
    drop(stdin);

    let status = child.wait()?;
    let stdout_lines = stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stdout reader thread panicked"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stderr reader thread panicked"))??;
    assert!(
        !status.success(),
        "renew-access-key should fail after profile switch; stderr={}",
        String::from_utf8_lossy(&stderr)
    );
    let events = stdout_lines
        .iter()
        .map(|line| serde_json::from_str::<Value>(line).map_err(Into::into))
        .collect::<anyhow::Result<Vec<_>>>()?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[2]["event"], "refresh_skipped");
    assert_eq!(events[2]["kind"], "access_key");
    assert_eq!(events[2]["reason"], "profile_changed");
    let store = CredentialStore::new(credential_file);
    assert_eq!(
        store.load_profiles()?.default_profile,
        "main",
        "the test should switch the default profile before save"
    );
    assert_eq!(
        store.load_profile("intl")?.access_key.as_deref(),
        Some("ACCESS_SECRET")
    );
    assert_eq!(
        store.load_profile("main")?.access_key.as_deref(),
        Some("MAIN_ACCESS_SECRET")
    );
    Ok(())
}

#[test]
fn auth_renew_access_key_auto_refresh_redacts_echoed_failure() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("ACCESS_SECRET_REFRESH")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let server = MockServer::start();
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "ACCESS_SECRET_REFRESH")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": -400,
            "message": "bad ACCESS_SECRET_REFRESH ACCESS_SECRET",
            "data": null
        }));
    });
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "renew-access-key", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(events[1]["event"], "refresh_failed");
    assert_eq!(
        events[1]["message"],
        "API returned code -400: bad <redacted> <redacted>"
    );
    assert_eq!(events[2]["event"], "ticket");
    let output_text = String::from_utf8(output)?;
    for secret in ["ACCESS_SECRET", "ACCESS_SECRET_REFRESH", "_REFRESH"] {
        assert!(!output_text.contains(secret));
    }
    refresh_mock.assert_calls(1);
    Ok(())
}

#[test]
fn auth_renew_access_key_treats_blank_stored_access_key_as_missing() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let store = CredentialStore::new(credential_file.clone());
    let mut profiles = store.load_profiles()?;
    profiles.set_profile("intl", Credentials::default().with_access_key("   "))?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_access_key_provider(
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    );
    profiles.set_profile_secrets("intl", secrets)?;
    store.save_profiles(&profiles)?;

    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .args([
            "auth",
            "renew-access-key",
            "--auth-base",
            "http://127.0.0.1:8080",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "credential_missing"
    );
    assert_eq!(events[1]["event"], "ticket");
    Ok(())
}

#[test]
fn auth_renew_access_key_auto_refresh_keeps_old_refresh_token_when_response_omits_one()
-> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    save_lifecycle_cli_profiles_with_access_key_secret(
        &credential_file,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::ManualImport)
            .with_checked_at_unix_millis(9_000_000_000_000),
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(true),
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("OLD_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    )?;
    let server = MockServer::start();
    let refresh_mock = server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/oauth2/refresh_token")
            .form_urlencoded_tuple("access_key", "ACCESS_SECRET")
            .form_urlencoded_tuple("refresh_token", "OLD_REFRESH_SECRET")
            .form_urlencoded_tuple("appkey", "4409e2ce8ffd12b8")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "token_info": {
                    "access_token": "AUTO_ACCESS_SECRET",
                    "expires_in": 60
                }
            }
        }));
    });
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .arg("--credential-profile")
        .arg("intl")
        .arg("--passport-base")
        .arg(server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(server.base_url())
        .args(["auth", "renew-access-key", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let events = json_lines(&output)?;

    assert_auto_refresh_events(&events);
    let profiles = CredentialStore::new(credential_file).load_profiles()?;
    let metadata = profiles.profile_metadata("intl")?;
    let access_key_metadata = metadata
        .credential(CredentialKind::AccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing auto-refreshed access-key metadata"))?;
    assert_eq!(access_key_metadata.refresh_token_present, Some(true));
    let secrets = profiles.profile_secrets("intl")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| anyhow::anyhow!("missing auto-refreshed access-key provider secret"))?;
    assert_eq!(secret.refresh_token.as_deref(), Some("OLD_REFRESH_SECRET"));
    assert_eq!(
        secret.refresh_provider,
        Some(AccessKeyRefreshProvider::BilibiliMainOauth2)
    );
    assert_eq!(
        secret.refresh_keypair,
        Some(AccessKeyRefreshKeypair::BiliTv)
    );
    let output_text = String::from_utf8(output)?;
    for secret in ["ACCESS_SECRET", "OLD_REFRESH_SECRET", "AUTO_ACCESS_SECRET"] {
        assert!(!output_text.contains(secret));
    }
    refresh_mock.assert_calls(1);
    Ok(())
}

fn assert_auto_refresh_events(events: &[Value]) {
    assert_eq!(events.len(), 3);
    assert_eq!(events[0]["event"], "decision");
    assert_eq!(
        events[0]["decision"]["automatic_refresh_readiness"],
        "ready"
    );
    assert_eq!(events[0]["decision"]["action"], "reauthorize");
    assert_eq!(events[1]["event"], "refreshed");
    assert_eq!(events[1]["refresh_provider"], "bilibili_main_oauth2");
    assert_eq!(events[1]["refresh_keypair"], "bili_tv");
    assert_eq!(events[2]["event"], "saved");
    assert_eq!(events[2]["saved"]["has_access_key"], true);
}

fn save_intl_access_key_profile(credential_file: &Path, access_key: &str) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "intl",
        Credentials::default().with_access_key(access_key.to_owned()),
    )?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_default_intl_access_key_profiles(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = CredentialProfiles::default();
    profiles.set_profile(
        "main",
        Credentials::default().with_access_key("MAIN_ACCESS_SECRET"),
    )?;
    profiles.set_profile(
        "intl",
        Credentials::default().with_access_key("ACCESS_SECRET"),
    )?;
    profiles.set_default_profile("intl")?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(1_000)
            .with_expires_at_unix_millis(2_000)
            .with_refresh_token_present(false),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn save_newer_intl_access_key_profile(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    let mut profiles = store.load_profiles()?;
    profiles.set_profile(
        "intl",
        Credentials::default().with_access_key("NEWER_ACCESS_SECRET"),
    )?;
    let mut metadata = CredentialProfileMetadata::default();
    metadata.set_credential(
        CredentialKind::AccessKey,
        CredentialLifecycleMetadata::default()
            .with_source(CredentialLifecycleSource::AccessKeyLogin)
            .with_access_key_provider(AccessKeyProvider::BalhBiliplus)
            .with_acquired_at_unix_millis(2_000)
            .with_expires_at_unix_millis(3_000)
            .with_refresh_token_present(true),
    );
    profiles.set_profile_metadata("intl", metadata)?;
    let mut secrets = CredentialProfileSecrets::default();
    secrets.set_access_key_provider(
        AccessKeyProvider::BalhBiliplus,
        AccessKeyProviderSecret::default()
            .with_refresh_token("NEWER_REFRESH_SECRET")
            .with_refresh_provider(AccessKeyRefreshProvider::BilibiliMainOauth2)
            .with_refresh_keypair(AccessKeyRefreshKeypair::BiliTv),
    );
    profiles.set_profile_secrets("intl", secrets)?;
    store.save_profiles(&profiles)?;
    Ok(())
}

fn assert_auto_refresh_output_is_redacted(output_text: &str) {
    for secret in [
        "ACCESS_SECRET",
        "OLD_REFRESH_SECRET",
        "AUTO_ACCESS_SECRET",
        "AUTO_REFRESH_SECRET",
    ] {
        assert!(!output_text.contains(secret));
    }
}

fn assert_auto_refresh_store(credential_file: &Path) -> anyhow::Result<()> {
    let store = CredentialStore::new(credential_file.to_path_buf());
    assert_eq!(
        store.load()?.cookie.as_deref(),
        Some("SESSDATA=COOKIE_SECRET")
    );
    assert_eq!(
        store.load_profile("intl")?.access_key.as_deref(),
        Some("AUTO_ACCESS_SECRET")
    );
    let profiles = store.load_profiles()?;
    let default_metadata = profiles.profile_metadata("default")?;
    assert_eq!(
        default_metadata
            .credential(CredentialKind::Cookie)
            .and_then(|metadata| metadata.checked_at_unix_millis),
        Some(9_000_000_000_000)
    );
    let metadata = profiles.profile_metadata("intl")?;
    let access_key_metadata = metadata
        .credential(CredentialKind::AccessKey)
        .ok_or_else(|| anyhow::anyhow!("missing auto-refreshed access-key metadata"))?;
    assert_eq!(
        access_key_metadata.access_key_provider,
        Some(AccessKeyProvider::BalhBiliplus)
    );
    assert_eq!(access_key_metadata.refresh_token_present, Some(true));
    let secrets = profiles.profile_secrets("intl")?;
    let secret = secrets
        .access_key_provider(AccessKeyProvider::BalhBiliplus)
        .ok_or_else(|| anyhow::anyhow!("missing auto-refreshed access-key provider secret"))?;
    assert_eq!(secret.refresh_token.as_deref(), Some("AUTO_REFRESH_SECRET"));
    assert_eq!(
        secret.refresh_provider,
        Some(AccessKeyRefreshProvider::BilibiliMainOauth2)
    );
    assert_eq!(
        secret.refresh_keypair,
        Some(AccessKeyRefreshKeypair::BiliTv)
    );
    Ok(())
}

#[test]
fn auth_login_access_key_requires_explicit_input_source() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let credential_file = temp.path().join("credentials.json");
    let output = bbdown_command()?
        .arg("--credential-file")
        .arg(&credential_file)
        .args(["auth", "login-access-key", "--json"])
        .write_stdin(r#"balh-login-credentials: {"access_key":"PIPE_SECRET"}"#)
        .assert()
        .failure()
        .get_output()
        .clone();
    let stderr = String::from_utf8(output.stderr)?;
    let stdout = String::from_utf8(output.stdout)?;

    assert!(stderr.contains("provide access-key login data through --stdin"));
    assert!(!stderr.contains("PIPE_SECRET"));
    assert!(!stdout.contains("PIPE_SECRET"));
    assert!(!credential_file.exists());
    Ok(())
}

#[test]
fn auth_qr_login_failures_do_not_save_credentials() -> anyhow::Result<()> {
    let expired_server = MockServer::start();
    let temp = tempfile::tempdir()?;
    let expired_credential_file = temp.path().join("expired-credentials.json");
    mock_expired_web_qr_login(&expired_server);

    let expired_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&expired_credential_file)
        .arg("--passport-base")
        .arg(expired_server.base_url())
        .args([
            "auth",
            "login-web",
            "--timeout-seconds",
            "2",
            "--poll-interval-seconds",
            "1",
            "--json",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8_lossy(&expired_output).contains("QR code expired"));
    assert!(!expired_credential_file.exists());

    let tv_server = MockServer::start();
    let timeout_credential_file = temp.path().join("timeout-credentials.json");
    let (slow_poll_base, shutdown, handle) = slow_poll_server()?;
    mock_tv_qr_create(&tv_server);

    let started = Instant::now();
    let timeout_output = bbdown_command()?
        .arg("--credential-file")
        .arg(&timeout_credential_file)
        .arg("--request-timeout-seconds")
        .arg("5")
        .arg("--tv-passport-base")
        .arg(tv_server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(slow_poll_base)
        .args([
            "auth",
            "login-tv",
            "--timeout-seconds",
            "1",
            "--poll-interval-seconds",
            "1",
            "--json",
        ])
        .assert()
        .failure()
        .get_output()
        .stderr
        .clone();
    let elapsed = started.elapsed();
    let _ = shutdown.send(());
    handle
        .join()
        .map_err(|_| anyhow::anyhow!("slow poll server thread panicked"))?;

    assert!(String::from_utf8_lossy(&timeout_output).contains("QR login timed out"));
    assert!(
        elapsed < Duration::from_secs(4),
        "QR timeout should bound a hung poll request, elapsed: {elapsed:?}"
    );
    assert!(!timeout_credential_file.exists());
    Ok(())
}

fn mock_web_qr_login(web_server: &MockServer) {
    web_server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/qrcode/generate")
            .query_param("source", "main-fe-header")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "url": "https://passport.example/scan?qrcode_key=WEBKEY",
                "qrcode_key": "WEBKEY"
            }
        }));
    });
    web_server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/qrcode/poll")
            .query_param("qrcode_key", "WEBKEY")
            .query_param("source", "main-fe-header")
            .header_missing("cookie");
        then.status(200)
            .header("Set-Cookie", "SESSDATA=sess; Path=/; Domain=.bilibili.com")
            .header("Set-Cookie", "bili_jct=csrf; Path=/; Domain=.bilibili.com")
            .json_body_obj(&serde_json::json!({
                "code": 0,
                "data": {
                    "code": 0,
                    "refresh_token": "WEB_REFRESH",
                    "url": "https://passport.biligame.com/crossDomain?source=main_web&go_url=https%3A%2F%2Fpassport.bilibili.com"
                }
            }));
    });
}

fn mock_expired_web_qr_login(web_server: &MockServer) {
    web_server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/qrcode/generate")
            .query_param("source", "main-fe-header")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "url": "https://passport.example/scan?qrcode_key=EXPIRED",
                "qrcode_key": "EXPIRED"
            }
        }));
    });
    web_server.mock(|when, then| {
        when.method(GET)
            .path("/x/passport-login/web/qrcode/poll")
            .query_param("qrcode_key", "EXPIRED")
            .query_param("source", "main-fe-header")
            .header_missing("cookie");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "code": 86038,
                "message": "expired"
            }
        }));
    });
}

fn run_web_qr_login(
    credential_file: &std::path::Path,
    web_server: &MockServer,
) -> anyhow::Result<Vec<u8>> {
    Ok(bbdown_command()?
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--passport-base")
        .arg(web_server.base_url())
        .args([
            "auth",
            "login-web",
            "--timeout-seconds",
            "2",
            "--poll-interval-seconds",
            "1",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone())
}

fn mock_tv_qr_create(tv_server: &MockServer) {
    tv_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/qrcode/auth_code")
            .header_missing("cookie")
            .form_urlencoded_tuple("auth_code", "")
            .form_urlencoded_tuple("mobi_app", "android_tv_yst")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "url": "https://tv.example/scan",
                "auth_code": "AUTH"
            }
        }));
    });
}

fn mock_tv_qr_login(tv_server: &MockServer) {
    mock_tv_qr_create(tv_server);
    tv_server.mock(|when, then| {
        when.method(POST)
            .path("/x/passport-tv-login/qrcode/poll")
            .header_missing("cookie")
            .form_urlencoded_tuple("auth_code", "AUTH")
            .form_urlencoded_tuple_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "access_token": "ACCESS",
                "refresh_token": "TV_REFRESH",
                "expires_in": 7200
            }
        }));
    });
}

fn run_tv_qr_login(
    credential_file: &std::path::Path,
    unused_passport_server: &MockServer,
    tv_server: &MockServer,
) -> anyhow::Result<Vec<u8>> {
    Ok(bbdown_command()?
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--passport-base")
        .arg(unused_passport_server.base_url())
        .arg("--tv-passport-base")
        .arg(tv_server.base_url())
        .arg("--tv-passport-poll-base")
        .arg(tv_server.base_url())
        .args([
            "auth",
            "login-tv",
            "--timeout-seconds",
            "2",
            "--poll-interval-seconds",
            "1",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone())
}

fn slow_poll_server() -> anyhow::Result<(String, mpsc::Sender<()>, thread::JoinHandle<()>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let base_url = format!("http://{}", listener.local_addr()?);
    let (shutdown_sender, shutdown_receiver) = mpsc::channel();
    let handle = thread::spawn(move || {
        loop {
            if shutdown_receiver.try_recv().is_ok() {
                break;
            }
            match listener.accept() {
                Ok((_stream, _address)) => {
                    let _ = shutdown_receiver.recv_timeout(Duration::from_secs(10));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    Ok((base_url, shutdown_sender, handle))
}

#[cfg(unix)]
fn write_fake_ffmpeg(dir: &Path, body: &str) -> anyhow::Result<std::path::PathBuf> {
    let path = dir.join("fake-ffmpeg");
    fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
    let mut permissions = fs::metadata(&path)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions)?;
    Ok(path)
}

fn mock_minimal_video_metadata(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
}

fn mock_minimal_download(server: &MockServer) {
    mock_minimal_video_metadata(server);
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": format!("{}/audio.m4s", server.base_url()),
                        "base_url": format!("{}/audio.m4s", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio.m4s");
        then.status(200).body("audio");
    });
}

struct RangeMediaServer {
    host: String,
    requests: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RangeMediaServer {
    fn start(bytes: Vec<u8>) -> anyhow::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let host = listener.local_addr()?.to_string();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let thread_requests = Arc::clone(&requests);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
                        let mut request_bytes = Vec::with_capacity(1024);
                        let mut chunk = [0_u8; 1024];
                        while let Ok(count) = stream.read(&mut chunk) {
                            if count == 0 {
                                break;
                            }
                            request_bytes.extend_from_slice(&chunk[..count]);
                            if request_bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                        if request_bytes.is_empty() {
                            continue;
                        }
                        let request = String::from_utf8_lossy(&request_bytes).into_owned();
                        thread_requests
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push(request.clone());
                        let range = request.lines().find_map(|line| {
                            line.strip_prefix("Range: bytes=")
                                .or_else(|| line.strip_prefix("range: bytes="))
                                .and_then(|range| range.trim().split_once('-'))
                                .and_then(|(start, end)| {
                                    Some((start.parse::<usize>().ok()?, end.parse::<usize>().ok()?))
                                })
                        });
                        let (status, body, range_header) =
                            if let Some((start, requested_end)) = range {
                                if start >= bytes.len() {
                                    (
                                        "416 Range Not Satisfiable",
                                        Vec::new(),
                                        format!("Content-Range: bytes */{}\r\n", bytes.len()),
                                    )
                                } else {
                                    let end = requested_end.min(bytes.len() - 1);
                                    (
                                        "206 Partial Content",
                                        bytes[start..=end].to_vec(),
                                        format!(
                                            "Content-Range: bytes {start}-{end}/{}\r\n",
                                            bytes.len()
                                        ),
                                    )
                                }
                            } else {
                                ("200 OK", bytes.clone(), String::new())
                            };
                        let headers = format!(
                            "HTTP/1.1 {status}\r\nAccept-Ranges: bytes\r\n{range_header}Content-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(headers.as_bytes());
                        let _ = stream.write_all(&body);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            host,
            requests,
            stop,
            thread: Some(thread),
        })
    }

    fn request_snapshot(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl Drop for RangeMediaServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn mock_minimal_download_with_remote_media_host(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": "http://pcdn.example:12000/video.m4s",
                        "base_url": "http://pcdn.example:12000/video.m4s"
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": "http://pcdn.example:12000/audio.m4s",
                        "base_url": "http://pcdn.example:12000/audio.m4s"
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("rewritten-video");
    });
}

fn mock_minimal_download_with_cover(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": format!("{}/audio.m4s", server.base_url()),
                        "base_url": format!("{}/audio.m4s", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {"subtitle": {"subtitles": []}}
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio.m4s");
        then.status(200).body("audio");
    });
    server.mock(|when, then| {
        when.method(GET).path("/cover.jpg");
        then.status(200).body("cover");
    });
}

fn mock_minimal_download_with_sidecars(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/playurl")
            .query_param("avid", "170001")
            .query_param("cid", "2")
            .query_param("try_look", "1");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "dash": {
                    "duration": 3,
                    "video": [{
                        "id": 80,
                        "baseUrl": format!("{}/video.m4s", server.base_url()),
                        "base_url": format!("{}/video.m4s", server.base_url())
                    }],
                    "audio": [{
                        "id": 30280,
                        "baseUrl": format!("{}/audio.m4s", server.base_url()),
                        "base_url": format!("{}/audio.m4s", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/player/v2")
            .query_param("aid", "170001")
            .query_param("cid", "2");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "subtitle": {
                    "subtitles": [{
                        "lan": "en",
                        "lan_doc": "English",
                        "subtitle_url": format!("{}/subtitle.ass", server.base_url())
                    }]
                }
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/video.m4s");
        then.status(200).body("video");
    });
    server.mock(|when, then| {
        when.method(GET).path("/audio.m4s");
        then.status(200).body("audio");
    });
    server.mock(|when, then| {
        when.method(GET).path("/cover.jpg");
        then.status(200).body("cover");
    });
    server.mock(|when, then| {
        when.method(GET).path("/subtitle.ass");
        then.status(200).body("[Script Info]");
    });
    server.mock(|when, then| {
        when.method(GET).path("/2.xml");
        then.status(200).body("<i/>");
    });
}

fn mock_minimal_cover_metadata(server: &MockServer) {
    server.mock(|when, then| {
        when.method(GET)
            .path("/x/web-interface/view")
            .query_param("aid", "170001");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "aid": 170_001,
                "bvid": "BV1xx411c7mD",
                "title": "Mock video",
                "pic": format!("{}/cover.jpg", server.base_url()),
                "pages": [{"page": 1, "cid": 2, "part": "Main"}]
            }
        }));
    });
    server.mock(|when, then| {
        when.method(GET).path("/cover.jpg");
        then.status(200).body("cover");
    });
}

fn archive_download_command(
    credential_file: &Path,
    server: &MockServer,
    output_dir: &Path,
    archive_file: &Path,
    decision: Option<&str>,
) -> anyhow::Result<Command> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(output_dir)
        .arg("--archive-file")
        .arg(archive_file)
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku")
        .arg("--json");
    if let Some(decision) = decision {
        command.arg("--on-duplicate").arg(decision);
    }
    Ok(command)
}

fn archive_download_command_without_json(
    credential_file: &Path,
    server: &MockServer,
    output_dir: &Path,
    archive_file: &Path,
    decision: Option<&str>,
) -> anyhow::Result<Command> {
    let mut command = bbdown_command()?;
    command
        .arg("--credential-file")
        .arg(credential_file)
        .arg("--api-base")
        .arg(server.base_url())
        .arg("download")
        .arg("av170001")
        .arg("--output-dir")
        .arg(output_dir)
        .arg("--archive-file")
        .arg(archive_file)
        .arg("--no-mux")
        .arg("--no-subtitles")
        .arg("--no-danmaku");
    if let Some(decision) = decision {
        command.arg("--on-duplicate").arg(decision);
    }
    Ok(command)
}

fn downloaded_file_path<'a>(json: &'a Value, kind: &str) -> anyhow::Result<&'a str> {
    json["entries"][0]["files"]
        .as_array()
        .and_then(|files| {
            files.iter().find_map(|file| {
                (file["kind"].as_str() == Some(kind))
                    .then(|| file["path"].as_str())
                    .flatten()
            })
        })
        .ok_or_else(|| anyhow::anyhow!("missing downloaded {kind} path"))
}

fn mock_intl_episode_metadata<'a>(
    server: &'a MockServer,
    access_key: &str,
    title: &str,
    aid: u64,
    cid: u64,
) -> httpmock::Mock<'a> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/intl/gateway/v2/ogv/view/app/season")
            .query_param("ep_id", "341736")
            .query_param("access_key", access_key);
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "result": {
                "season_id": 34613,
                "title": title,
                "modules": [{
                    "data": {
                        "episodes": [
                            {"aid": aid, "cid": cid, "id": 341_736, "title": "1", "long_title": "Start"}
                        ]
                    }
                }]
            }
        }));
    })
}

fn mock_intl_episode_playurl<'a>(
    server: &'a MockServer,
    access_key: &str,
    cid: u64,
    video_url: &str,
) -> httpmock::Mock<'a> {
    server.mock(|when, then| {
        when.method(GET)
            .path("/intl/gateway/v2/ogv/playurl")
            .query_param("ep_id", "341736")
            .query_param("cid", cid.to_string())
            .query_param("platform", "android")
            .query_param("mobi_app", "bstar_a")
            .query_param("area", "th")
            .query_param("s_locale", "zh_SG")
            .query_param("access_key", access_key)
            .query_param_exists("sign");
        then.status(200).json_body_obj(&serde_json::json!({
            "code": 0,
            "data": {
                "video_info": {
                    "timelength": 42_000,
                    "stream_list": [{
                        "stream_info": {"quality": 80},
                        "dash_video": {
                            "base_url": video_url,
                            "width": 1280,
                            "height": 720,
                            "bandwidth": 900,
                            "codecs": "avc1"
                        }
                    }],
                    "dash_audio": []
                }
            }
        }));
    })
}

fn server_authority(server: &MockServer) -> anyhow::Result<String> {
    let parsed = url::Url::parse(&server.base_url())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow::anyhow!("mock server base URL has no host"))?;
    Ok(parsed
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")))
}

fn json_lines(output: &[u8]) -> anyhow::Result<Vec<Value>> {
    String::from_utf8(output.to_vec())?
        .lines()
        .map(|line| serde_json::from_str(line).map_err(Into::into))
        .collect()
}

fn json_object_lines(output: &[u8]) -> anyhow::Result<Vec<Value>> {
    String::from_utf8(output.to_vec())?
        .lines()
        .filter(|line| line.trim_start().starts_with('{'))
        .map(|line| serde_json::from_str(line).map_err(Into::into))
        .collect()
}

#[cfg(unix)]
fn send_sigint(pid: u32) -> anyhow::Result<()> {
    let status = StdCommand::new("kill")
        .arg("-INT")
        .arg(pid.to_string())
        .status()?;
    if !status.success() {
        return Err(anyhow::anyhow!("failed to send SIGINT to child process"));
    }
    Ok(())
}

#[cfg(unix)]
fn wait_with_output_timeout(
    mut child: std::process::Child,
    timeout: Duration,
) -> anyhow::Result<Output> {
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow::anyhow!("child stdout was not piped"))?;
    let mut stderr = child
        .stderr
        .take()
        .ok_or_else(|| anyhow::anyhow!("child stderr was not piped"))?;
    let stdout_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output)?;
        Ok(output)
    });
    let stderr_reader = thread::spawn(move || -> std::io::Result<Vec<u8>> {
        let mut output = Vec::new();
        stderr.read_to_end(&mut output)?;
        Ok(output)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(anyhow::anyhow!("child process did not exit after SIGINT"));
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stdout = stdout_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stdout reader thread panicked"))??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| anyhow::anyhow!("stderr reader thread panicked"))??;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn bbdown_command() -> anyhow::Result<Command> {
    let mut command = Command::cargo_bin("bbdown")?;
    for name in CLI_OVERRIDE_ENV_VARS {
        command.env_remove(name);
    }
    Ok(command)
}

#[cfg(unix)]
fn bbdown_std_command() -> StdCommand {
    let mut command = StdCommand::new(assert_cmd::cargo::cargo_bin("bbdown"));
    for name in CLI_OVERRIDE_ENV_VARS {
        command.env_remove(name);
    }
    command
}
