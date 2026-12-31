//! Cloud mode (#1791): route memory/room/doc commands to a remote endpoint.
//!
//! `UTEKE_BASE_URL` set (with `UTEKE_CLOUD_TOKEN`) makes the CLI talk to a remote
//! (`uteke-serve`, or Uteke Cloud with the CORE subset of
//! `kontrak-core-cloud/02-daftar-core`) instead of opening the local store.
//! Requests and parsing are those of the local server client in
//! [`super::server`]; where Uteke Cloud differs (methods, wrapped answers),
//! [`cloud_wire`] translates.
//!
//! Precedence: `--store` stays local-only — when it is passed, cloud mode is
//! off for that invocation (explicit user intent, not a silent fallback).
//! Env unset → behavior unchanged. Env set but the token missing → warn and
//! use the local store; `UTEKE_STRICT=1` turns that into a hard error.

use crate::cli::{Cli, Commands, DocCommands, RoomCommands, SkillCommands};
use crate::output;
use std::time::Duration;

/// Where the remote endpoint lives. When set (and `--store` is not), memory,
/// room and document commands target it instead of the local store.
pub(crate) const BASE_URL_ENV: &str = "UTEKE_BASE_URL";
/// Bearer token for the remote endpoint. The cloud REST API already accepts
/// it (#1791, verified live 2026-11-17).
pub(crate) const TOKEN_ENV: &str = "UTEKE_CLOUD_TOKEN";
/// When `1`, an incomplete cloud setup (`UTEKE_BASE_URL` without a token)
/// fails the command instead of warning and falling back to the local store.
pub(crate) const STRICT_ENV: &str = "UTEKE_STRICT";

/// The resolved cloud target, or `None` when cloud mode is off.
pub(crate) enum CloudDecision {
    /// Route to this endpoint.
    Cloud(CloudTarget),
    /// Run locally, unchanged (env unset, or `--store` passed).
    Local,
    /// Incomplete setup: run locally, print this warning first. Only with
    /// strict mode off.
    LocalWithWarning(String),
    /// Incomplete setup under strict mode: fail with this message.
    StrictError(String),
}

// Skill push and pull live beside the cloud-mode helpers as a child module, so they use
// `env`, `build_client` and `parse_json_value` without widening their visibility.
#[path = "skill_cloud.rs"]
pub(crate) mod skill_cloud;

#[path = "cloud_wire.rs"]
pub(crate) mod cloud_wire;

pub(crate) struct CloudTarget {
    pub(crate) base_url: String,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

/// Decide the target for this invocation. `store_override` is the explicit
/// `--store` value, which keeps the run local (#1791: `--store` stays
/// local-only).
pub(crate) fn resolve(store_override: Option<&str>) -> CloudDecision {
    let Some(base_url) = env(BASE_URL_ENV) else {
        return CloudDecision::Local;
    };
    if store_override.is_some() {
        return CloudDecision::Local;
    }
    // One trailing slash would double up in `{base}/{path}` joins.
    let base_url = base_url.trim_end_matches('/').to_string();
    if env(TOKEN_ENV).is_none() {
        let msg = format!(
            "{TOKEN_ENV} is not set: the command would run against {base_url} without \
             credentials. Set the token, or unset {BASE_URL_ENV} for the local store."
        );
        let strict = env(STRICT_ENV).is_some_and(|v| v == "1");
        return if strict {
            CloudDecision::StrictError(msg)
        } else {
            CloudDecision::LocalWithWarning(format!(
                "Warning: {msg} Falling back to the local store."
            ))
        };
    }
    CloudDecision::Cloud(CloudTarget { base_url })
}

/// Commands this module can route. Everything else is refused in cloud mode:
/// silently running it against the local store would split the data between
/// two databases (#1439 lesson, applied to the cloud target).
fn routed(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Remember { .. }
            | Commands::Recall { .. }
            | Commands::Search { .. }
            | Commands::List { .. }
            | Commands::Get { .. }
            | Commands::Stats
            | Commands::Forget { .. }
            | Commands::Room { .. }
            | Commands::Doc { .. }
            // Skill reads (#804 fase 2): the same REMOTE read-only wire the
            // OSS server serves (`POST /skill/{search,list,show,similar}`).
            | Commands::Skill {
                command: SkillCommands::Search { .. }
                    | SkillCommands::List { .. }
                    | SkillCommands::Show { .. }
                    | SkillCommands::Similar { .. },
            }
    )
}

/// Commands that keep running against the local store even with the cloud env
/// set, instead of the "not supported in cloud mode" refusal. Two groups:
/// - `doctor` (#804 fase 2): a local diagnostics report that additionally
///   reports the configured target;
/// - the skill library writes (`index`, `approve`, `record`, `lint`): the
///   local library is personal (OSS); the team library is the cloud's via
///   MCP/portal, and there is no upload wire — so these are local by design.
pub(crate) fn runs_locally(command: &Commands) -> bool {
    matches!(
        command,
        Commands::Doctor
            | Commands::Skill {
                command: SkillCommands::Index { .. }
                    | SkillCommands::Approve { .. }
                    | SkillCommands::Record { .. }
                    | SkillCommands::Lint { .. },
            }
    )
}

/// Short name for error messages.
fn command_name(command: &Commands) -> &'static str {
    match command {
        Commands::Remember { .. } => "remember",
        Commands::Recall { .. } => "recall",
        Commands::Search { .. } => "search",
        Commands::List { .. } => "list",
        Commands::Get { .. } => "get",
        Commands::Stats => "stats",
        Commands::Forget { .. } => "forget",
        Commands::Room { .. } => "room",
        Commands::Doc { .. } => "doc",
        Commands::Doctor => "doctor",
        Commands::Skill { .. } => "skill",
        _ => "this command",
    }
}

/// Wrapper for main.rs (sema gate: no visibility change on existing symbols).
pub(crate) fn cloud_command_name(command: &Commands) -> &'static str {
    command_name(command)
}

/// The HTTP client for the remote endpoint: bearer token on every request,
/// a bounded wait so an unreachable remote fails instead of hanging.
///
/// A token that cannot be a header value (a trailing newline from a secrets
/// file, for example) is an error, not a silent unauthenticated run: an
/// unauthenticated request would fail remotely with a confusing 401 (or, on a
/// misconfigured server, write into someone else's workspace). The timeouts
/// are part of the contract with the caller — a build that loses them would
/// hang on an unreachable remote — so a client build failure errors too.
fn build_client() -> Result<reqwest::blocking::Client, String> {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10));
    if let Some(token) = env(TOKEN_ENV) {
        let value =
            reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
                format!(
                    "{TOKEN_ENV} cannot be used as an Authorization header value (control \
                    characters or whitespace outside the header alphabet?). Trim it or \
                    re-export it."
                )
            })?;
        let mut value = value;
        value.set_sensitive(true);
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(reqwest::header::AUTHORIZATION, value);
        builder = builder.default_headers(headers);
    }
    builder
        .build()
        .map_err(|e| format!("Failed to build the HTTP client for the remote: {e}"))
}

fn parse_json_value(resp: reqwest::blocking::Response) -> Result<serde_json::Value, String> {
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().unwrap_or_default();
        return Err(format!("Cloud returned {status}: {body}"));
    }
    let data: serde_json::Value = resp.json().map_err(|e| format!("Parse error: {e}"))?;
    // What the remote says about its own answer (keyword matches only, an
    // ignored namespace) has no place in the parsed shapes.
    if let Some(warning) = data["warning"]
        .as_str()
        .and_then(uteke_core::namespace_deprecation::strip_deprecation)
    {
        eprintln!("Warning: {warning}");
    }
    Ok(data)
}

fn parse<T: serde::de::DeserializeOwned>(data: serde_json::Value) -> Result<T, String> {
    serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))
}

/// The most hits Uteke Cloud returns for one recall.
const CLOUD_RECALL_MAX: usize = 100;

/// Recall flags Uteke Cloud has no field for. It has one ranking, which is
/// `fusion`.
fn recall_flags_cloud_ignores(args: &super::recall::RecallArgs<'_>) -> Vec<&'static str> {
    [
        (!args.tags.is_empty(), "--tags"),
        (args.entity.is_some(), "--entity"),
        (args.category.is_some(), "--category"),
        (args.strategy.is_some_and(|s| s != "fusion"), "--strategy"),
        (args.enrich, "--enrich"),
        (args.explain, "--explain"),
    ]
    .into_iter()
    .filter_map(|(set, flag)| set.then_some(flag))
    .collect()
}

fn strip_deprecation(data: &mut serde_json::Value) {
    if let Some(w) = data["warning"].as_str() {
        data["warning"] = match uteke_core::namespace_deprecation::strip_deprecation(w) {
            Some(rest) => serde_json::Value::String(rest),
            None => serde_json::Value::Null,
        };
    }
}

/// Route the command to the cloud endpoint. Only [`routed`] commands reach
/// this; every other variant is refused by [`run`]'s guard.
pub(crate) fn run(cli: &Cli, target: &CloudTarget) -> Result<(), String> {
    let command = &cli.command;
    if !routed(command) {
        return Err(format!(
            "'{}' is not supported in cloud mode ({} set). \
             Unset {} to run it against the local store.",
            command_name(command),
            BASE_URL_ENV,
            BASE_URL_ENV,
        ));
    }
    let base_url = &cloud_wire::api_base(&target.base_url);
    let client = build_client()?;
    let ns = cli.namespace.as_deref().unwrap_or("default");

    match command {
        Commands::Remember {
            content,
            tags,
            r#type,
            entity,
            category,
            meta,
            room,
            author,
            timestamp,
            detect_contradiction,
            source,
            source_type,
            author_type,
            valid_from,
            valid_until,
        } => {
            // The timestamp anchor is a prefix of the content (#1232), applied
            // before the request exactly as on a local store.
            let content = match timestamp {
                Some(ts) => super::anchor::apply_timestamp_anchor(content, ts)?,
                None => content.clone(),
            };
            let resp = if let Some(room_id) = room {
                // Sent nowhere, these would be lost without a word.
                let lost: Vec<&str> = [
                    (*detect_contradiction, "--detect-contradiction"),
                    (source.is_some(), "--source"),
                    (source_type.is_some(), "--source-type"),
                    (author_type.is_some(), "--author-type"),
                    (valid_from.is_some(), "--valid-from"),
                    (valid_until.is_some(), "--valid-until"),
                ]
                .into_iter()
                .filter_map(|(set, flag)| set.then_some(flag))
                .collect();
                if !lost.is_empty() {
                    return Err(format!(
                        "remember flag(s) {} have no wire field together with --room; store the \
                         memory without --room, then `uteke room link` it",
                        lost.join(", ")
                    ));
                }
                // A room write is `POST /room/remember` on the wire. `uteke-serve`
                // creates a missing room, Uteke Cloud answers 404.
                client
                    .post(format!("{base_url}/room/remember"))
                    .json(&serde_json::json!({
                        "room_id": room_id,
                        "content": content,
                        "tags": tags,
                        "type": r#type,
                        "author": author,
                        "metadata": uteke_core::metadata_from_cli_flags(
                            entity.as_deref(),
                            category.as_deref(),
                            meta,
                        ),
                        "namespace": ns,
                    }))
                    .send()
                    .map_err(|e| format!("Cloud error: {e}"))?
            } else {
                // `POST /remember` takes no `room` (#1439); the plain write
                // carries the typed request shared with HTTP and MCP (#1343).
                let body = uteke_core::RememberInput {
                    content,
                    tags: tags.clone(),
                    namespace: Some(ns.to_string()),
                    memory_type: r#type.clone(),
                    metadata: uteke_core::metadata_from_cli_flags(
                        entity.as_deref(),
                        category.as_deref(),
                        meta,
                    ),
                    author: author.clone(),
                    detect_contradiction: *detect_contradiction,
                    source: source.clone(),
                    source_type: source_type.clone(),
                    author_type: author_type.clone(),
                    valid_from: valid_from.clone(),
                    valid_until: valid_until.clone(),
                    ..uteke_core::RememberInput::default()
                }
                .to_http_body();
                client
                    .post(format!("{base_url}/remember"))
                    .json(&body)
                    .send()
                    .map_err(|e| format!("Cloud error: {e}"))?
            };
            let mut data = parse_json_value(resp).map_err(|e| match room {
                Some(room_id) if e.contains("room_not_found") => format!(
                    "Room '{room_id}' does not exist on the remote; nothing was stored. \
                     Create it with `uteke room create {room_id}`."
                ),
                _ => e,
            })?;
            strip_deprecation(&mut data);
            if let Some(room_id) = room {
                data["room_id"] = serde_json::json!(room_id);
            }
            if cli.json {
                println!("{data}");
            } else if let Some(room_id) = room {
                println!(
                    "\u{2713} Memory stored in room '{room_id}'\n  ID: {}",
                    data["id"]
                );
            } else {
                println!("\u{2713} Memory stored\n  ID: {}", data["id"]);
                // Uteke Cloud embeds after it answers (`embedding_queued`).
                if data["embedding_written"] == false && data["embedding_queued"] != true {
                    println!(
                        "  \u{26a0} Embedding NOT written by the remote; it is keyword-searchable only."
                    );
                }
            }
        }
        Commands::Recall { .. } => {
            let args = super::recall::RecallArgs::from_command(command)
                .expect("a recall command carries recall flags");
            // The wire has no field for some flags; dropping them silently
            // would return a differently-ranked result than local (#1332).
            let unsupported = super::server::shared_recall_flags_unsupported(&args);
            if !unsupported.is_empty() {
                return Err(format!(
                    "recall flag(s) {} have no wire field on the remote API; unset {} for the local store",
                    unsupported.join(", "),
                    BASE_URL_ENV,
                ));
            }
            args.check_rendering()?;
            if args.search_type == Some("doc") && cloud_wire::is_cloud(&client, base_url)? {
                return Err(
                    "recall --type doc: Uteke Cloud recalls memories only; use `uteke doc search` \
                     for documents"
                        .to_string(),
                );
            }
            cloud_wire::refuse_on_cloud(
                &client,
                base_url,
                "recall",
                &recall_flags_cloud_ignores(&args),
            )?;
            let input = args.input(Some(ns));
            let resp = client
                .post(format!("{base_url}/recall"))
                .json(&input.to_http_body())
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let data = parse_json_value(resp)?;
            if input.search_type.as_deref() == Some("all") {
                let memories_only = match cloud_wire::recall_is_memories_only(&data) {
                    Some(known) => known,
                    None => cloud_wire::is_cloud(&client, base_url)?,
                };
                if memories_only {
                    eprintln!(
                        "Note: Uteke Cloud recalled memories only; documents were not searched \
                         (`uteke doc search`)."
                    );
                }
            }
            let data = cloud_wire::recall(data, &input);
            let output = super::server::shared_recall_output(data, &input)?;
            let min_score = match &output {
                uteke_core::recall_exec::RecallOutput::Memories { min_score, .. } => *min_score,
                _ => args.min.unwrap_or(0.0),
            };
            super::recall::render(cli, &args, output, min_score);
        }
        Commands::Search {
            query, limit, tags, ..
        } => {
            if !tags.is_empty() {
                cloud_wire::refuse_on_cloud(&client, base_url, "search", &["--tags"])?;
            }
            let resp = client
                .post(format!("{base_url}/search"))
                .json(&serde_json::json!({
                    "query": query,
                    "limit": limit,
                    "tags": tags,
                    "namespace": ns,
                }))
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let results = cloud_wire::search_results(parse_json_value(resp)?);
            let results: Vec<uteke_core::SearchResult> = parse(results)?;
            if cli.json {
                output::print_json(&results);
            } else {
                output::print_search_human(&results);
            }
        }
        Commands::List {
            entity: Some(_), ..
        }
        | Commands::List {
            category: Some(_), ..
        } => {
            return Err(format!(
                "--entity/--category have no wire field on the remote list; unset {} for the local store",
                BASE_URL_ENV,
            ));
        }
        Commands::List {
            tag,
            limit,
            offset,
            at,
            ..
        } => {
            let body = uteke_core::ListInput {
                tag: tag.clone(),
                limit: Some(*limit),
                offset: Some(*offset),
                namespace: Some(ns.to_string()),
                at: at.clone(),
                ..uteke_core::ListInput::default()
            }
            .to_http_body();
            let url = format!("{base_url}/list");
            let data = cloud_wire::send_or_other_method(client.post(&url).json(&body), || {
                if at.is_some() {
                    return Err(format!(
                        "list --at: Uteke Cloud lists current memories only; use `uteke recall \
                         --at`, or unset {BASE_URL_ENV} for the local store"
                    ));
                }
                let page = [("limit", limit), ("offset", offset)];
                let tag: Vec<_> = tag.iter().map(|t| ("tag", t)).collect();
                cloud_wire::send(client.get(&url).query(&page).query(&tag))
            })?;
            let memories: Vec<uteke_core::Memory> = parse(cloud_wire::list(data, "memories"))?;
            if cli.json {
                output::print_json(&memories);
            } else {
                output::print_list_human(&memories);
            }
        }
        Commands::Get { id } => {
            // `GET /memory?id=` on uteke-serve, `GET /memory/{id}` on Cloud.
            let url = format!("{base_url}/memory");
            let data =
                cloud_wire::send_or_other_method(client.get(&url).query(&[("id", id)]), || {
                    cloud_wire::send(client.get(format!("{url}/{}", urlencoding::encode(id))))
                })?;
            let memory: uteke_core::Memory = parse(data)?;
            if cli.json {
                output::print_json(&memory);
            } else {
                output::print_get_human(&memory);
            }
        }
        Commands::Stats => {
            let resp = client
                .get(format!("{base_url}/stats"))
                .query(&[("namespace", ns)])
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let stats: uteke_core::StoreStats = parse(parse_json_value(resp)?)?;
            if cli.json {
                output::print_json(&stats);
            } else {
                output::print_stats_human(&stats);
            }
        }
        Commands::Forget {
            id,
            tag,
            cold,
            all,
            confirm,
            reason,
        } => {
            if id.is_none() && tag.is_none() && (*cold || *all) {
                return Err(format!(
                    "--cold and --all are local operations; unset {} for the local store",
                    BASE_URL_ENV,
                ));
            }
            if let Some(id) = id
                && !super::forget::confirm_single(id, *confirm)
            {
                println!("Cancelled.");
                return Ok(());
            }
            let input = uteke_core::ForgetInput {
                id: id.clone(),
                tag: tag.clone(),
                namespace: Some(ns.to_string()),
                reason: reason.clone(),
            };
            let Some(path) = input.to_http_path(|v| urlencoding::encode(v).into_owned()) else {
                return Err("Provide an ID or --tag".into());
            };
            let resp = client
                .delete(format!("{base_url}{path}"))
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let mut data = parse_json_value(resp)?;
            strip_deprecation(&mut data);
            if cli.json {
                println!("{data}");
            } else if let Some(id) = id {
                println!("\u{2713} Memory forgotten: {id}");
            } else if let Some(tag) = tag {
                println!(
                    "\u{2713} Deleted {} memories with tag '{tag}'",
                    data["deleted"]
                );
            }
        }
        Commands::Room { command } => run_room(cli, &client, base_url, ns, command)?,
        Commands::Doc { command } => run_doc(cli, &client, base_url, command)?,
        Commands::Skill { command } => run_skill(cli, &client, base_url, command)?,
        _ => unreachable!("routed() gates every variant handled above"),
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn run_room(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base_url: &str,
    ns: &str,
    command: &RoomCommands,
) -> Result<(), String> {
    let post = |path: &str, body: serde_json::Value| -> Result<serde_json::Value, String> {
        let resp = client
            .post(format!("{base_url}{path}"))
            .json(&body)
            .send()
            .map_err(|e| format!("Cloud error: {e}"))?;
        parse_json_value(resp)
    };
    match command {
        RoomCommands::Create { room_id, title } => {
            let data = post(
                "/room/create",
                serde_json::json!({ "room_id": room_id, "title": title, "namespace": ns }),
            )?;
            let warning = data["warnings"][0].as_str().map(str::to_string);
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"created": room_id, "namespace": ns})
                );
            } else {
                println!("\u{2713} Room '{room_id}' created");
            }
            if let Some(w) = warning {
                eprintln!("Warning: {w}");
            }
        }
        RoomCommands::Rename { old_id, new_id } => {
            let data = post(
                "/room/rename",
                serde_json::json!({ "from": old_id, "to": new_id }),
            )?;
            let warning = data["warnings"][0].as_str().map(str::to_string);
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"renamed": old_id, "to": new_id, "room": data["room"]})
                );
            } else {
                println!(
                    "\u{2713} Room '{old_id}' renamed to '{new_id}' ('{old_id}' still works as an alias)"
                );
            }
            if let Some(w) = warning {
                eprintln!("Warning: {w}");
            }
        }
        RoomCommands::Update {
            room_id,
            title,
            description,
        } => {
            let data = post(
                "/room/update",
                serde_json::json!({ "room_id": room_id, "title": title, "description": description }),
            )?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&data["room"]).unwrap());
            } else {
                println!("\u{2713} Room '{room_id}' updated");
            }
        }
        RoomCommands::MoveMemory {
            memory_id,
            from_room,
            to_room,
        } => {
            // A 404 means no link in the source room; surface it like local.
            let data = post(
                "/room/memory/move",
                serde_json::json!({
                    "memory_id": memory_id,
                    "from_room": from_room,
                    "to_room": to_room,
                }),
            )?;
            if data["moved"].is_null() && data["error"].is_null() {
                return Err(format!(
                    "Memory '{memory_id}' has no link in room '{from_room}'"
                ));
            }
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "moved": memory_id,
                        "from_room": from_room,
                        "to_room": to_room,
                    })
                );
            } else {
                println!("\u{2713} Memory '{memory_id}' moved from '{from_room}' to '{to_room}'");
            }
        }
        RoomCommands::Link {
            memory_id,
            room,
            author,
        } => {
            let data = post(
                "/room/memory",
                serde_json::json!({
                    "memory_id": memory_id,
                    "room": room,
                    "author": author,
                }),
            )?;
            let id = data["memory_id"].as_str().unwrap_or(memory_id);
            let linked = data["linked"].as_bool().unwrap_or(false);
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "memory_id": id,
                        "room": room,
                        "linked": linked,
                        "already_linked": !linked,
                    })
                );
            } else if linked {
                println!("\u{2713} Memory '{id}' added to room '{room}'");
            } else {
                println!("\u{2713} Memory '{id}' was already in room '{room}'");
            }
        }
        RoomCommands::List { namespace } => {
            let resp = client
                .get(format!("{base_url}/room/list"))
                .query(&[("namespace", namespace)])
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let rooms: Vec<uteke_core::Room> = parse(cloud_wire::rooms(parse_json_value(resp)?))?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&rooms).unwrap());
            } else if rooms.is_empty() {
                println!("No rooms found.");
            } else {
                println!("Found {} room(s):\n", rooms.len());
                for room in &rooms {
                    let title = room.title.as_deref().unwrap_or("(untitled)");
                    println!("  {}  {}", room.id, title);
                    println!(
                        "    namespace: {}  created: {}",
                        room.namespace,
                        room.created_at.get(..19).unwrap_or(&room.created_at)
                    );
                }
            }
        }
        RoomCommands::Stats { room_id } => {
            let resp = client
                .post(format!("{base_url}/room/stats"))
                .json(&serde_json::json!({ "room_id": room_id }))
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            // Uteke Cloud counts memories only: print what the remote knows,
            // never a zero for what it does not say.
            let stats = parse_json_value(resp)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&stats).unwrap());
            } else {
                let text = |key: &str| stats[key].as_str();
                println!("Room: {}", text("room_id").unwrap_or(room_id));
                if let Some(title) = text("title") {
                    println!("  Title: {title}");
                }
                println!("  Memories: {}", stats["memory_count"]);
                if let Some(participants) = stats["participants"].as_array() {
                    println!("  Participants: {}", participants.len());
                    if !participants.is_empty() {
                        let names: Vec<_> =
                            participants.iter().filter_map(|p| p.as_str()).collect();
                        println!("    {}", names.join(", "));
                    }
                }
                if let Some(created) = text("created_at") {
                    println!("  Created: {}", created.get(..19).unwrap_or(created));
                }
                if let Some(last) = text("last_activity") {
                    println!("  Last activity: {}", last.get(..19).unwrap_or(last));
                }
            }
        }
        RoomCommands::Search {
            query,
            limit,
            namespace,
        } => {
            let hits = post(
                "/room/search",
                serde_json::json!({ "query": query, "limit": limit, "namespace": namespace }),
            )?;
            let hits: Vec<uteke_core::RoomSearchHit> = parse(cloud_wire::room_hits(hits))?;
            if cli.json {
                output::print_json(&hits);
            } else {
                output::print_room_search_human(&hits);
            }
        }
        RoomCommands::Recall {
            room_id,
            query,
            query_flag,
            author,
            limit,
            min,
        } => {
            let effective_query = query.as_ref().or(query_flag.as_ref());
            let mut ignored = Vec::new();
            if author.is_some() {
                ignored.push("--author");
            }
            if min.is_some() && effective_query.is_some() {
                ignored.push("--min");
            }
            cloud_wire::refuse_on_cloud(client, base_url, "room recall", &ignored)?;
            // 0 means every memory; Uteke Cloud would read it as one and has a
            // ceiling, so ask for that much and say so when it is reached.
            let capped = *limit == 0 && cloud_wire::is_cloud(client, base_url)?;
            let limit = if capped { CLOUD_RECALL_MAX } else { *limit };
            let mut body = serde_json::json!({
                "room_id": room_id,
                "author": author,
                "limit": limit,
            });
            if let Some(q) = effective_query {
                body["query"] = serde_json::json!(q);
                if let Some(m) = min {
                    body["min_score"] = serde_json::json!(m);
                }
            }
            let data = post("/room/recall", body)?;
            if capped && data["results"].as_array().map(Vec::len) == Some(limit) {
                eprintln!(
                    "Note: Uteke Cloud returns at most {limit} memories of a room; there may be more."
                );
            }
            if effective_query.is_some() {
                let results: Vec<uteke_core::SearchResult> =
                    parse(cloud_wire::search_results(data))?;
                if cli.json {
                    output::print_json(&results);
                } else if results.is_empty() {
                    println!("No matching memories found in room {room_id}.");
                } else {
                    output::print_room_semantic_human(room_id, &results);
                }
            } else {
                let memories: Vec<uteke_core::Memory> = parse(cloud_wire::list(data, "results"))?;
                if cli.json {
                    println!("{}", serde_json::to_string_pretty(&memories).unwrap());
                } else if memories.is_empty() {
                    println!("No memories found in room {room_id}.");
                } else {
                    println!(
                        "Found {} memory/memories in room {room_id}:\n",
                        memories.len()
                    );
                    for (i, m) in memories.iter().enumerate() {
                        let preview = uteke_core::safe_truncate(&m.content, 80);
                        let tags = if m.tags.is_empty() {
                            String::new()
                        } else {
                            format!(" [{}]", m.tags.join(", "))
                        };
                        println!(
                            "  {}. {} (ns: {}){}\n     ID: {}",
                            i + 1,
                            preview,
                            m.namespace,
                            tags,
                            &m.id[..8.min(m.id.len())],
                        );
                    }
                }
            }
        }
        RoomCommands::Delete { room_id, confirm } => {
            if !confirm {
                eprintln!("This will delete room {room_id} and all memory links.");
                eprintln!("Memories themselves are NOT deleted. Use --confirm to proceed.");
                return Err("Operation not confirmed".to_string());
            }
            let resp = client
                .delete(format!("{base_url}/room/delete"))
                .query(&[("room_id", room_id)])
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            let data = parse_json_value(resp)?;
            let unlinked = data["unlinked_memories"].as_u64().unwrap_or(0);
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "deleted": room_id,
                        "unlinked_memories": unlinked,
                    })
                );
            } else {
                println!(
                    "Room {room_id} unregistered. {unlinked} memory link(s) removed; the memories are retained. Delete a memory with `uteke forget <id>`."
                );
            }
        }
        RoomCommands::Summary { room_id } => {
            let data = post("/room/summary", serde_json::json!({ "room_id": room_id }))?;
            if data["room_id"].is_null() {
                return Err(format!("Room not found: {room_id}"));
            }
            let summary: uteke_core::RoomSummary =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap());
            } else {
                println!("Room: {}", summary.room_id);
                if let Some(title) = &summary.title {
                    println!("  Title: {title}");
                }
                println!("  Memories: {}", summary.total_memories);
                println!("  Participants: {}", summary.participants.join(", "));
                println!(
                    "  Time: {} → {}",
                    summary.time_range.earliest, summary.time_range.latest
                );
            }
        }
        RoomCommands::Document { room_id } => {
            let data = post(
                "/room/summary-document",
                serde_json::json!({ "room_id": room_id }),
            )?;
            if data["room_id"].is_null() {
                return Err(format!("Room not found: {room_id}"));
            }
            let doc: uteke_core::RoomDocument =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&doc).unwrap());
            } else {
                output::print_room_document_human(&doc);
            }
        }
        RoomCommands::AddDocument { room_id, doc_slug } => {
            let resp = client
                .put(format!("{base_url}/room/document/add"))
                .json(&serde_json::json!({ "room_id": room_id, "doc_slug": doc_slug }))
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            parse_json_value(resp)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "room_id": room_id,
                        "doc_slug": doc_slug,
                        "linked": true,
                    })
                );
            } else {
                println!("Linked document '{doc_slug}' to room '{room_id}'.");
            }
        }
        RoomCommands::RemoveDocument { room_id, doc_slug } => {
            let resp = client
                .delete(format!("{base_url}/room/document/remove"))
                .json(&serde_json::json!({ "room_id": room_id, "doc_slug": doc_slug }))
                .send()
                .map_err(|e| format!("Cloud error: {e}"))?;
            parse_json_value(resp)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "room_id": room_id,
                        "doc_slug": doc_slug,
                        "linked": false,
                    })
                );
            } else {
                println!("Unlinked document '{doc_slug}' from room '{room_id}'.");
            }
        }
        RoomCommands::ListDocuments { room_id } => {
            let data = post(
                "/room/document/list",
                serde_json::json!({ "room_id": room_id }),
            )?;
            let docs: Vec<String> = serde_json::from_value(data["doc_slugs"].clone())
                .map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "room_id": room_id, "documents": docs })
                );
            } else if docs.is_empty() {
                println!("No documents linked to room '{room_id}'.");
            } else {
                println!("Documents linked to room '{room_id}':");
                for slug in &docs {
                    println!("  \u{2022} {slug}");
                }
            }
        }
        RoomCommands::ListRooms { doc_slug } => {
            let data = post(
                "/doc/room/list",
                serde_json::json!({ "doc_slug": doc_slug }),
            )?;
            let rooms: Vec<String> = serde_json::from_value(data["room_ids"].clone())
                .map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "doc_slug": doc_slug, "rooms": rooms })
                );
            } else if rooms.is_empty() {
                println!("No rooms reference document '{doc_slug}'.");
            } else {
                println!("Rooms referencing document '{doc_slug}':");
                for room_id in &rooms {
                    println!("  \u{2022} {room_id}");
                }
            }
        }
        RoomCommands::Consolidate { .. } => {
            return Err(format!(
                "'room consolidate' is not supported in cloud mode ({} set); unset {} for the local store",
                BASE_URL_ENV, BASE_URL_ENV,
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn run_doc(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base_url: &str,
    command: &DocCommands,
) -> Result<(), String> {
    let post = |path: &str, body: serde_json::Value| -> Result<serde_json::Value, String> {
        let resp = client
            .post(format!("{base_url}{path}"))
            .json(&body)
            .send()
            .map_err(|e| format!("Cloud error: {e}"))?;
        parse_json_value(resp)
    };
    match command {
        DocCommands::Create {
            slug,
            title,
            file,
            content,
            tags,
            parent,
        } => {
            let doc_content = if let Some(c) = content {
                c.clone()
            } else if let Some(f) = file {
                if f == "-" {
                    use std::io::Read;
                    let mut buf = String::new();
                    std::io::stdin()
                        .read_to_string(&mut buf)
                        .map_err(|e| format!("Failed to read stdin: {e}"))?;
                    buf
                } else {
                    std::fs::read_to_string(f).map_err(|e| format!("Failed to read file: {e}"))?
                }
            } else {
                return Err("Provide --content <text> or --file <path>".into());
            };
            let doc_title = title.clone().unwrap_or_else(|| {
                doc_content
                    .lines()
                    .find(|l| l.starts_with("# "))
                    .map(|l| l.trim_start_matches("# ").to_string())
                    .unwrap_or_else(|| slug.replace('-', " "))
            });
            let data = post(
                "/doc/create",
                serde_json::json!({
                    "slug": slug,
                    "title": doc_title,
                    "content": doc_content,
                    "tags": tags,
                    "parent": parent,
                }),
            )?;
            let id = data["id"].as_str().unwrap_or_default().to_string();
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({
                        "id": id,
                        "slug": slug,
                        "parent": parent,
                        "status": "created",
                    })
                );
            } else {
                println!("\u{2713} Document '{slug}' created (id: {id})");
                println!("  Title: {doc_title}");
                println!("  Size:  {} chars", doc_content.len());
                if let Some(p) = parent {
                    println!("  Parent: {p}");
                }
            }
        }
        DocCommands::Get { id_or_slug } => {
            // The wire takes `id` or `slug` (id wins); a CLI argument that is
            // not a UUID travels as the slug. `uuid` is already in the tree via
            // uteke-core, but the CLI does not depend on it: a full UUID is
            // 36 characters with four dashes in the right places, which a slug
            // never is (slugs are lowercase alphanumeric plus dashes).
            let field_name = if looks_like_uuid(id_or_slug) {
                "id"
            } else {
                "slug"
            };
            let url = format!("{base_url}/doc/get");
            let request = client
                .post(&url)
                .json(&serde_json::json!({ field_name: id_or_slug }));
            let data = cloud_wire::send_or_other_method(request, || {
                cloud_wire::send(client.get(&url).query(&[(field_name, id_or_slug)]))
            })?;
            if data.get("slug").is_none() {
                return Err(format!("Document '{id_or_slug}' not found"));
            }
            let doc: uteke_core::Document = parse(cloud_wire::document(data))?;
            if cli.json {
                output::print_json(&doc);
            } else {
                println!("Title: {} (depth: {})", doc.title, doc.depth);
                println!("Slug:  {}", doc.slug);
                println!(
                    "v{} | {} | {}",
                    doc.version, doc.content_type, doc.updated_at
                );
                if let Some(ref pid) = doc.parent_id {
                    println!("Parent: {pid}");
                }
                if !doc.tags.is_empty() {
                    println!("Tags:  {}", doc.tags.join(", "));
                }
                println!();
                println!("{}", doc.content);
            }
        }
        DocCommands::List {
            limit,
            tree,
            namespace,
        } => {
            if *tree {
                return Err(format!(
                    "--tree needs per-document children walks; unset {} for the local store",
                    BASE_URL_ENV,
                ));
            }
            let url = format!("{base_url}/doc/list");
            let request = client.post(&url).json(&serde_json::json!({
                "namespace": namespace.clone().or_else(|| cli.namespace.clone()),
                "limit": limit
            }));
            let data = cloud_wire::send_or_other_method(request, || {
                cloud_wire::send(client.get(&url).query(&[("limit", limit)]))
            })?;
            // Kept as JSON: Uteke Cloud lists no version, date of change or
            // depth, and a made-up one would look real.
            let docs: Vec<serde_json::Value> = parse(cloud_wire::list(data, "documents"))?;
            if cli.json {
                output::print_json(&docs);
            } else if docs.is_empty() {
                println!("No documents found.");
            } else {
                println!("Documents");
                println!("─────────────────────────────────────────────────────");
                for d in &docs {
                    let text = |key: &str| d[key].as_str().unwrap_or("-");
                    let version = d["version"]
                        .as_i64()
                        .map_or("-".to_string(), |v| format!("v{v}"));
                    let depth_indicator = match d["depth"].as_u64() {
                        Some(depth) if depth > 0 => {
                            format!("  {}", "\u{203a}".repeat(depth as usize))
                        }
                        _ => String::new(),
                    };
                    println!(
                        "  {:<20} {:<30} {version}  {}{depth_indicator}",
                        output::char_prefix(text("slug"), 20),
                        output::char_prefix(text("title"), 30),
                        output::char_prefix(text("updated_at"), 10),
                    );
                }
                println!();
                println!("{} document(s)", docs.len());
            }
        }
        DocCommands::Children { parent, limit } => {
            let request = client
                .post(format!("{base_url}/doc/list"))
                .json(&serde_json::json!({ "parent": parent, "limit": limit }));
            let data = cloud_wire::send_or_other_method(request, || {
                Err(format!(
                    "'doc children' is not supported by Uteke Cloud: its document list has no \
                     parent filter. Unset {BASE_URL_ENV} to run it against the local store."
                ))
            })?;
            let docs: Vec<uteke_core::DocumentSummary> =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                output::print_json(&docs);
            } else if docs.is_empty() {
                println!("No children for '{parent}'.");
            } else {
                println!("Children of '{parent}'");
                println!("─────────────────────────────────────────────────────");
                for d in &docs {
                    println!(
                        "  {:<20} {:<30} v{}  {}",
                        output::char_prefix(&d.slug, 20),
                        output::char_prefix(&d.title, 30),
                        d.version,
                        output::char_prefix(&d.updated_at, 10)
                    );
                }
                println!();
                println!("{} child(ren)", docs.len());
            }
        }
        DocCommands::Search { query, limit, mode } => {
            let data = post(
                "/doc/search",
                serde_json::json!({ "query": query, "limit": limit, "mode": mode }),
            )?;
            let results: Vec<uteke_core::DocumentSearchResult> =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            if cli.json {
                output::print_json(&results);
            } else if results.is_empty() {
                println!("No documents found for '{query}'.");
            } else {
                println!("Search results for '{query}' (mode: {mode})");
                println!("─────────────────────────────────────────────────────");
                for r in &results {
                    let depth_indicator = if r.document.depth > 0 {
                        format!("  {}", "\u{203a}".repeat(r.document.depth as usize))
                    } else {
                        String::new()
                    };
                    println!(
                        "  {:<20} {:<30} {:.3} {}",
                        output::char_prefix(&r.document.slug, 20),
                        output::char_prefix(&r.document.title, 30),
                        r.score,
                        depth_indicator
                    );
                    if !r.chunk_heading.is_empty() {
                        println!("    \u{21b3} {}", output::char_prefix(&r.chunk_heading, 60));
                    }
                    if !r.chunk_snippet.is_empty() {
                        let snippet = output::char_prefix(&r.chunk_snippet, 80);
                        println!("    \"{}\"", snippet);
                    }
                }
                println!();
                println!("{} result(s)", results.len());
            }
        }
        DocCommands::Delete { id } => {
            let field_name = if looks_like_uuid(id) { "id" } else { "slug" };
            let url = format!("{base_url}/doc/delete");
            let request = client.delete(&url).query(&[(field_name, id)]);
            let data = cloud_wire::send_or_other_method(request, || {
                // Uteke Cloud deletes by id only.
                let id = if field_name == "id" {
                    serde_json::json!(id)
                } else {
                    let found = client
                        .get(format!("{base_url}/doc/get"))
                        .query(&[("slug", id)]);
                    parse_json_value(cloud_wire::send(found)?)?["id"].take()
                };
                cloud_wire::send(client.post(&url).json(&serde_json::json!({ "id": id })))
            })?;
            let deleted = data["deleted"].as_bool().unwrap_or(false);
            // Uteke Cloud does not say how many it removed.
            let subtree_size = data["subtree_size"].as_u64();
            if !deleted {
                return Err(format!("Document not found: {id}"));
            }
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({ "deleted": id, "subtree_size": subtree_size })
                );
            } else {
                println!("\u{2713} Document deleted: {id}");
                if let Some(size) = subtree_size.filter(|n| *n > 1) {
                    println!("  {size} document(s) removed (cascade)");
                }
            }
        }
        _ => {
            return Err(format!(
                "'doc {}' is not supported in cloud mode ({} set). Unset {} for the local store.",
                command_name_doc(command),
                BASE_URL_ENV,
                BASE_URL_ENV,
            ));
        }
    }
    Ok(())
}

/// A full UUID: 36 characters, four dashes at 8/13/18/23, hex elsewhere.
/// Good enough to pick the `id` field over `slug` on `/doc/get` and
/// `/doc/delete`; a slug never carries this shape.
fn looks_like_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                *b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn command_name_doc(command: &DocCommands) -> &'static str {
    match command {
        DocCommands::Create { .. } => "create",
        DocCommands::Get { .. } => "get",
        DocCommands::List { .. } => "list",
        DocCommands::Children { .. } => "children",
        DocCommands::Search { .. } => "search",
        DocCommands::Delete { .. } => "delete",
        DocCommands::Move { .. } => "move",
        DocCommands::Breadcrumbs { .. } => "breadcrumbs",
        DocCommands::Descendants { .. } => "descendants",
        DocCommands::Similar { .. } => "similar",
        DocCommands::Duplicates { .. } => "duplicates",
        DocCommands::Update { .. } => "update",
        DocCommands::Export { .. } => "export",
    }
}

/// Route a read-only skill operation to the cloud (#804 fase 2). The wire is
/// `POST /skill/{search,list,show,similar}` — the REMOTE read-only
/// shapes `uteke_core::skill_remote` pins, which the OSS server serves and a
/// cloud endpoint implements identically. `index`, `approve` and `record`
/// never reach here: they run locally ([`runs_locally`]) because the local
/// library is personal and there is no upload wire.
#[allow(clippy::too_many_lines)]
fn run_skill(
    cli: &Cli,
    client: &reqwest::blocking::Client,
    base_url: &str,
    command: &SkillCommands,
) -> Result<(), String> {
    let post = |path: &str, body: serde_json::Value| -> Result<serde_json::Value, String> {
        let resp = client
            .post(format!("{base_url}{path}"))
            .json(&body)
            .send()
            .map_err(|e| format!("Cloud error: {e}"))?;
        parse_json_value(resp)
    };
    // The envelope is the server's (`--json` prints it as-is; the local shapes
    // differ: search wraps its hits, list omits `source_path`), so the human
    // rendering works from the parsed remote types, not the local report ones.
    match command {
        SkillCommands::Search {
            query,
            limit,
            mode,
            approved,
        } => {
            let data = post(
                "/skill/search",
                serde_json::json!({
                    "query": query,
                    "mode": mode,
                    "limit": limit,
                    "approved_only": approved,
                }),
            )?;
            if cli.json {
                println!("{data}");
                return Ok(());
            }
            let hits: Vec<uteke_core::skill_library::SkillHit> =
                serde_json::from_value(data["hits"].clone())
                    .map_err(|e| format!("Parse error: {e}"))?;
            super::skill::cloud_print_lines(super::skill::cloud_render_hits(&hits));
        }
        SkillCommands::List { status, limit } => {
            // A version waiting for review is `draft` here, `pending_approval`
            // in Uteke Cloud's filter.
            let filter = match status.as_deref() {
                Some("draft") if cloud_wire::is_cloud(client, base_url)? => {
                    Some("pending_approval")
                }
                other => other,
            };
            let data = post(
                "/skill/list",
                serde_json::json!({ "status": filter, "limit": limit }),
            )?;
            if status.is_none() && data["status"] == "approved" {
                eprintln!(
                    "Note: Uteke Cloud lists approved skills only; `--status draft` shows the \
                     ones waiting for review."
                );
            }
            if cli.json {
                println!("{data}");
                return Ok(());
            }
            let skills: Vec<uteke_core::skill_remote::SkillRemoteSummary> =
                serde_json::from_value(data["skills"].clone())
                    .map_err(|e| format!("Parse error: {e}"))?;
            print_remote_list(&skills);
        }
        SkillCommands::Show { slug } => {
            let data = post("/skill/show", serde_json::json!({ "slug": slug }))?;
            if cli.json {
                println!("{data}");
                return Ok(());
            }
            let detail: uteke_core::skill_remote::SkillRemoteDetail =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            print_remote_show(&detail);
        }
        SkillCommands::Similar {
            slug,
            text,
            file,
            threshold,
            limit,
        } => {
            let (subject, body) = match (slug, text, file) {
                (Some(s), _, _) => (
                    format!("'{s}'"),
                    serde_json::json!({ "slug": s, "threshold": threshold, "limit": limit }),
                ),
                (None, Some(t), _) => (
                    "the text".to_string(),
                    serde_json::json!({ "text": t, "threshold": threshold, "limit": limit }),
                ),
                (None, None, Some(f)) => (
                    "the text".to_string(),
                    serde_json::json!({
                        "text": super::skill::cloud_read_draft(f)?,
                        "threshold": threshold,
                        "limit": limit,
                    }),
                ),
                (None, None, None) => {
                    return Err(
                        "Provide a skill slug, or --text <text>, or --file <path> (- for stdin)"
                            .into(),
                    );
                }
            };
            let data = post("/skill/similar", body)?;
            if cli.json {
                println!("{data}");
                return Ok(());
            }
            let report: uteke_core::skill_library::SkillSimilarReport =
                serde_json::from_value(data).map_err(|e| format!("Parse error: {e}"))?;
            super::skill::cloud_print_lines(super::skill::cloud_render_similar(&subject, &report));
        }
        // `index`, `lint`, `approve`, `record` are refused by `routed()` and
        // passed through to the local store by `runs_locally()` before `run`.
        _ => unreachable!("routed() gates every skill variant handled above"),
    }
    Ok(())
}

/// Human rendering of a remote `skill list`: the same columns as the local
/// one, minus `source_path` (the remote shape never carries the server path).
fn print_remote_list(skills: &[uteke_core::skill_remote::SkillRemoteSummary]) {
    if skills.is_empty() {
        println!("The remote skill library is empty.");
        return;
    }
    for s in skills {
        println!(
            "{:<28} {:<8} {}  {}",
            output::char_prefix(&s.slug, 28),
            s.status,
            super::skill::cloud_short_hash(&s.hash),
            output::char_prefix(s.description.as_deref().unwrap_or(""), 60)
        );
    }
}

/// Human rendering of a remote `skill show`: the local layout minus
/// `source_path`.
fn print_remote_show(d: &uteke_core::skill_remote::SkillRemoteDetail) {
    let c = &d.current;
    println!("{} ({})", d.slug, c.status);
    println!("  hash:     {}", c.hash);
    if let Some(o) = &d.owner {
        println!("  owner:    {o}");
    }
    if let Some(n) = &c.name {
        println!("  name:     {n}");
    }
    if let Some(desc) = &c.description {
        println!("  about:    {desc}");
    }
    println!(
        "  valid:    {}   pinned: {}   locked: {}",
        c.valid, c.pinned, c.locked
    );
    match (&c.approved_at, &d.approved_hash) {
        (Some(at), Some(_)) => println!(
            "  approved: {at} by {}",
            c.approved_by.as_deref().unwrap_or("-")
        ),
        _ => println!("  approved: no"),
    }
    for i in &c.issues {
        println!(
            "  {}: {} ({})",
            super::skill::cloud_severity_label(i.severity),
            i.message,
            i.code
        );
    }
    println!("  files ({}, {} bytes):", c.file_count, c.total_bytes);
    for f in &c.files {
        println!(
            "    {}{}  {} bytes",
            f.path,
            if f.indexed { "" } else { " (hashed only)" },
            f.bytes
        );
    }
    println!(
        "  usage:    recalled {}, loaded {}, succeeded {}, failed {}",
        d.usage.recalled, d.usage.loaded, d.usage.succeeded, d.usage.failed
    );
    println!("  versions:");
    for v in &d.versions {
        println!(
            "    {} {:<8} {}{}",
            super::skill::cloud_short_hash(&v.hash),
            v.status,
            v.created_at,
            if v.current { "  (current)" } else { "" }
        );
    }
    println!("  ledger:");
    for l in &d.ledger {
        println!(
            "    #{} {} {:<9} {} -> {} {}",
            l.seq,
            l.at,
            l.action,
            l.before_hash
                .as_deref()
                .map_or("-", super::skill::cloud_short_hash),
            l.after_hash
                .as_deref()
                .map_or("-", super::skill::cloud_short_hash),
            l.actor.as_deref().unwrap_or("")
        );
    }
}

/// One `Target:` line for `uteke doctor` (#804 fase 2): what this CLI talks
/// to. `GET /api/v2/stats` is a CORE read, so a 200 identifies a live Uteke
/// API endpoint; anything else is reported, never silently ignored.
pub(crate) fn target_notice(store_override: Option<&str>) -> String {
    let local = || {
        if store_override.is_some() && env(BASE_URL_ENV).is_some() {
            "Target: local library (--store overrides the configured server)".to_string()
        } else {
            "Target: local library (no server configured)".to_string()
        }
    };
    match resolve(store_override) {
        CloudDecision::Cloud(target) => match probe_stats(&target.base_url) {
            Ok(()) => format!(
                "Target: Uteke Cloud ({}) — team skill library available",
                target.base_url
            ),
            Err(e) => format!(
                "Target: Uteke Cloud ({}) — unreachable: {e}",
                target.base_url
            ),
        },
        CloudDecision::Local
        | CloudDecision::LocalWithWarning(_)
        | CloudDecision::StrictError(_) => local(),
    }
}

/// Probe `GET /stats` (200 = a live Uteke API endpoint).
fn probe_stats(base_url: &str) -> Result<(), String> {
    let client = build_client()?;
    let resp = client
        .get(format!("{}/stats", cloud_wire::api_base(base_url)))
        .send()
        .map_err(|e| format!("{e}"))?;
    let status = resp.status();
    if status.is_success() {
        Ok(())
    } else {
        Err(format!("HTTP {status}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // All cases mutate process-global env vars, so they run sequentially
    // inside ONE #[test] (same lesson as the ort_init / resolve_store tests).
    #[allow(unsafe_code)] // env var mutation (edition 2024) in one serialized test
    #[test]
    fn resolve_precedence_and_fallbacks() {
        static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _g = ENV.lock().unwrap();
        // SAFETY: serialized by ENV; no other thread of this crate reads
        // these variables while the test runs.
        unsafe {
            std::env::remove_var(BASE_URL_ENV);
            std::env::remove_var(TOKEN_ENV);
            std::env::remove_var(STRICT_ENV);
        }

        // Env unset → local, unchanged.
        assert!(matches!(resolve(None), CloudDecision::Local));

        // `--store` passed → local even with the cloud env set: the flag
        // names a local store, explicit user intent wins (#1791).
        unsafe { std::env::set_var(BASE_URL_ENV, "https://uteke.example") };
        unsafe { std::env::set_var(TOKEN_ENV, "tok") };
        assert!(matches!(
            resolve(Some("/tmp/other-store")),
            CloudDecision::Local
        ));

        // Full setup → cloud, with the trailing slash trimmed once.
        match resolve(None) {
            CloudDecision::Cloud(t) => assert_eq!(t.base_url, "https://uteke.example"),
            _ => panic!("full setup must resolve to cloud"),
        }
        unsafe { std::env::set_var(BASE_URL_ENV, "https://uteke.example/") };
        match resolve(None) {
            CloudDecision::Cloud(t) => assert_eq!(t.base_url, "https://uteke.example"),
            _ => panic!("a trailing slash must be trimmed"),
        }

        // Token missing → warn-and-local by default.
        unsafe { std::env::remove_var(TOKEN_ENV) };
        match resolve(None) {
            CloudDecision::LocalWithWarning(w) => {
                assert!(w.contains(TOKEN_ENV) && w.contains("local store"), "{w}")
            }
            _ => panic!("a missing token must warn and fall back"),
        }

        // ...and a hard error under strict mode.
        unsafe { std::env::set_var(STRICT_ENV, "1") };
        match resolve(None) {
            CloudDecision::StrictError(m) => assert!(m.contains(TOKEN_ENV), "{m}"),
            _ => panic!("strict mode must refuse to fall back"),
        }

        // STRICT values other than "1" are not strict.
        unsafe { std::env::set_var(STRICT_ENV, "0") };
        assert!(matches!(resolve(None), CloudDecision::LocalWithWarning(_)));

        unsafe {
            std::env::remove_var(BASE_URL_ENV);
            std::env::remove_var(TOKEN_ENV);
            std::env::remove_var(STRICT_ENV);
        }
    }

    #[test]
    fn skill_routing_decisions() {
        let search = Commands::Skill {
            command: SkillCommands::Search {
                query: "pdf".into(),
                limit: 5,
                mode: "hybrid".into(),
                approved: false,
            },
        };
        let list = Commands::Skill {
            command: SkillCommands::List {
                status: None,
                limit: 50,
            },
        };
        let show = Commands::Skill {
            command: SkillCommands::Show {
                slug: "pdf-extract".into(),
            },
        };
        let similar = Commands::Skill {
            command: SkillCommands::Similar {
                slug: None,
                text: Some("extract text".into()),
                file: None,
                threshold: None,
                limit: 10,
            },
        };
        assert!(routed(&search) && routed(&list) && routed(&show) && routed(&similar));

        let index = Commands::Skill {
            command: SkillCommands::Index {
                dir: "skills".into(),
                owner: None,
                actor: None,
            },
        };
        let approve = Commands::Skill {
            command: SkillCommands::Approve {
                reference: "pdf-extract@abcdef123456".into(),
                actor: None,
            },
        };
        let record = Commands::Skill {
            command: SkillCommands::Record {
                slug: "pdf-extract".into(),
                event: "loaded".into(),
            },
        };
        let lint = Commands::Skill {
            command: SkillCommands::Lint { dir: None },
        };
        for local in [index, approve, record, lint] {
            assert!(!routed(&local), "skill writes stay local");
            assert!(
                runs_locally(&local),
                "skill writes pass through to the local store"
            );
        }
        assert!(runs_locally(&Commands::Doctor));
        assert!(!routed(&Commands::Doctor));
        // Reads are routed, never passed through to a split-brain local run.
        assert!(!runs_locally(&search));
    }

    #[test]
    fn uuid_detection_picks_the_doc_wire_field() {
        assert!(looks_like_uuid("a1b2c3d4-e5f6-4789-a012-3456789abcde"));
        assert!(!looks_like_uuid("release-procedure")); // slug
        assert!(!looks_like_uuid("a1b2c3d4e5f64789a0123456789abcde")); // no dashes
        assert!(!looks_like_uuid("a1b2c3d4-e5f6-4789-a012-3456789abcd")); // 35 chars
        assert!(!looks_like_uuid("a1b2c3d4+e5f6-4789-a012-3456789abcde")); // bad dash spot
        assert!(!looks_like_uuid("g1b2c3d4-e5f6-4789-a012-3456789abcde")); // g is not hex
    }
}
