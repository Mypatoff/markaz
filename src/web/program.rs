//! Settings > Program (owner): the version and data folder, backups (make one now, download,
//! upload from another PC, restore), and updating from GitHub.

use std::time::Duration;

use askama::Template;
use axum::extract::{Form, Multipart, Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::{Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render};
use crate::auth::{CurrentUser, RequireOwner};
use crate::backup::{self, BackupFile};
use crate::error::AppResult;
use crate::state::AppState;
use crate::update::{self, Release};
use crate::{audit, desktop};

/// Backups can be big; the database of a centre is a few MB, so this is plenty.
pub const MAX_UPLOAD_BYTES: usize = 200 * 1024 * 1024;

/// What the "Check for updates" button found.
pub struct UpdateInfo {
    pub latest: String,
    pub newer: bool,
    pub notes: String,
}

#[derive(Template)]
#[template(path = "centre/program.html")]
struct ProgramPage {
    p: Page,
    tab: &'static str,
    version: &'static str,
    data_dir: String,
    phone_url: Option<String>,
    backups: Vec<BackupFile>,
    update: Option<UpdateInfo>,
    update_error: Option<String>,
    notice: Option<Notice>,
}

async fn program_page(
    state: &AppState,
    user: &CurrentUser,
    update: Option<UpdateInfo>,
    update_error: Option<String>,
    notice: Option<Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/program").await?;
    let (phone_url, _) = super::settings::phone_address(state);
    render(ProgramPage {
        p,
        tab: "program",
        version: env!("CARGO_PKG_VERSION"),
        data_dir: state.data_dir.display().to_string(),
        phone_url,
        backups: backup::list(&state.backups_dir())?,
        update,
        update_error,
        notice,
    })
}

pub async fn show(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    program_page(&state, &user, None, None, notice).await
}

// ---------------------------------------------------------------------------------- backups

pub async fn backup_now(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    let name = backup::backup_now(&state.db, &state.backups_dir(), state.now(), "manual").await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "backup.made",
        &name,
    )
    .await?;
    Ok(redirect_ok("/settings/program", "backup_made"))
}

/// Downloads one backup file (to keep it on a flash drive, or to move to a new PC).
pub async fn download(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(name): Path<String>,
) -> AppResult<Response> {
    let path = state.backups_dir().join(&name);
    if !backup::is_valid_name(&name) || !path.is_file() {
        return not_found_page(&state, &user).await;
    }
    let bytes = tokio::fs::read(&path).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Adds a backup file from another PC to the list (it can then be restored).
pub async fn upload(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    mut multipart: Multipart,
) -> AppResult<Response> {
    let mut bytes = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("file") {
            bytes = field.bytes().await.ok();
            break;
        }
    }
    let Some(bytes) = bytes.filter(|b| !b.is_empty()) else {
        return Ok(redirect_err("/settings/program", "backup_not_usable"));
    };
    let dir = state.backups_dir();
    std::fs::create_dir_all(&dir)?;
    let at = state.now();
    let name = format!(
        "markaz-{}-{:02}{:02}{:02}-uploaded.db",
        crate::format::iso_date(at.date()),
        at.hour(),
        at.minute(),
        at.second()
    );
    let part = dir.join(format!("{name}.part"));
    tokio::fs::write(&part, &bytes).await?;
    if !backup::is_usable(&part).await {
        let _ = std::fs::remove_file(&part);
        return Ok(redirect_err("/settings/program", "backup_not_usable"));
    }
    std::fs::rename(&part, dir.join(&name))?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "backup.uploaded",
        &name,
    )
    .await?;
    Ok(redirect_ok("/settings/program", "backup_uploaded"))
}

#[derive(Deserialize)]
pub struct RestoreForm {
    name: String,
    #[serde(default)]
    confirm: Option<String>,
}

#[derive(Template)]
#[template(path = "restarting.html")]
struct RestartingPage {
    p: Page,
    message: &'static str,
    /// Seconds before the page reloads.
    wait: u32,
}

/// Puts a backup in place of today's data. A copy of today's data is made first, then the program
/// restarts with the backup.
pub async fn restore(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<RestoreForm>,
) -> AppResult<Response> {
    let path = state.backups_dir().join(&form.name);
    if !backup::is_valid_name(&form.name) || !path.is_file() {
        return not_found_page(&state, &user).await;
    }
    if form.confirm.is_none() {
        return Ok(redirect_err("/settings/program", "restore_needs_confirm"));
    }
    if !backup::is_usable(&path).await {
        return Ok(redirect_err("/settings/program", "backup_not_usable"));
    }
    if !state.can_restart {
        return Ok(redirect_err("/settings/program", "restart_not_possible"));
    }
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "backup.restored",
        &form.name,
    )
    .await?;
    tracing::warn!("restoring the backup {}", form.name);

    let task_state = state.clone();
    let name = form.name.clone();
    tokio::spawn(async move {
        // Let this answer reach the browser first.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let dir = task_state.backups_dir();
        if let Err(err) =
            backup::backup_now(&task_state.db, &dir, task_state.now(), "before-restore").await
        {
            tracing::error!(
                "no copy of today's data could be made, so nothing was restored: {err:#}"
            );
            return;
        }
        task_state.db.close().await;
        if let Err(err) = backup::replace_database(&task_state.data_dir, &dir.join(&name)) {
            tracing::error!("restoring {name} failed: {err}");
        }
        desktop::restart_self();
    });

    let p = Page::for_user(&state, &user, "settings", "/settings/program").await?;
    render(RestartingPage {
        message: p.t("program.restoring"),
        p,
        wait: 8,
    })
}

// ---------------------------------------------------------------------------------- updates

async fn fetch_release() -> Result<Option<Release>, String> {
    match tokio::task::spawn_blocking(update::latest_release).await {
        Ok(Ok(release)) => Ok(release),
        Ok(Err(err)) => Err(format!("{err:#}")),
        Err(err) => Err(err.to_string()),
    }
}

pub async fn check(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    match fetch_release().await {
        // Nothing published yet: for the person at the desk, this is the newest version.
        Ok(None) => {
            let info = UpdateInfo {
                latest: env!("CARGO_PKG_VERSION").to_owned(),
                newer: false,
                notes: String::new(),
            };
            program_page(&state, &user, Some(info), None, None).await
        }
        Ok(Some(release)) => {
            let info = UpdateInfo {
                latest: release.version.to_string(),
                newer: update::is_newer(&release),
                notes: release.notes,
            };
            program_page(&state, &user, Some(info), None, None).await
        }
        Err(err) => {
            tracing::warn!("update check failed: {err}");
            let text = format!(
                "{}: {err}",
                super::i18n::get(user.language, "program.update_failed")
            );
            program_page(&state, &user, None, Some(text), None).await
        }
    }
}

/// Downloads and checks the newest installer, then runs it; the installer restarts the program.
pub async fn install(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
) -> AppResult<Response> {
    if !cfg!(windows) || !state.can_restart {
        return Ok(redirect_err("/settings/program", "update_windows_only"));
    }
    let release = match fetch_release().await {
        Ok(Some(release)) if update::is_newer(&release) => release,
        Ok(_) => return Ok(redirect_ok("/settings/program", "up_to_date")),
        Err(err) => {
            let text = format!(
                "{}: {err}",
                super::i18n::get(user.language, "program.update_failed")
            );
            return program_page(&state, &user, None, Some(text), None).await;
        }
    };
    let to_download = release.clone();
    let installer =
        match tokio::task::spawn_blocking(move || update::download_installer(&to_download)).await {
            Ok(Ok(path)) => path,
            Ok(Err(err)) => {
                let text = format!(
                    "{}: {err:#}",
                    super::i18n::get(user.language, "program.update_failed")
                );
                return program_page(&state, &user, None, Some(text), None).await;
            }
            Err(err) => return Err(err.into()),
        };
    let details = format!("{} -> {}", env!("CARGO_PKG_VERSION"), release.version);
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "program.updated",
        &details,
    )
    .await?;
    tracing::warn!("installing version {}", release.version);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        match update::run_installer(&installer) {
            // The installer closes and restarts the program; leave it the field.
            Ok(()) => std::process::exit(0),
            Err(err) => tracing::error!("{err:#}"),
        }
    });
    let p = Page::for_user(&state, &user, "settings", "/settings/program").await?;
    render(RestartingPage {
        message: p.t("program.updating"),
        p,
        wait: 30,
    })
}
