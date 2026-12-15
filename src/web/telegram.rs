//! Settings > Telegram (owner): the bot's token, what it sends, the owner's code; and the
//! student card's Telegram section (staff): the parents' code and link.

use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::response::Response;
use serde::Deserialize;

use super::{Notice, NoticeQuery, Page, not_found_page, redirect_err, redirect_ok, render, ticked};
use crate::auth::{CurrentUser, RequireOwner, RequireStaff};
use crate::error::AppResult;
use crate::i18n;
use crate::state::AppState;
use crate::store::telegram::TelegramSettings;
use crate::telegram::{self, MAX_ATTEMPTS};
use crate::{audit, store};

pub struct HourChoice {
    pub value: i64,
    pub label: String,
    pub selected: bool,
}

#[derive(Template)]
#[template(path = "centre/telegram.html")]
struct TelegramPage {
    p: Page,
    tab: &'static str,
    settings: TelegramSettings,
    owner_code: String,
    owner_link: Option<String>,
    remind_days: Vec<HourChoice>,
    summary_hours: Vec<HourChoice>,
    waiting: i64,
    sent: i64,
    last_error: String,
    errors: Vec<String>,
    notice: Option<Notice>,
}

impl TelegramPage {
    fn has_token(&self) -> bool {
        !self.settings.token.is_empty()
    }
}

async fn telegram_page(
    state: &AppState,
    user: &CurrentUser,
    errors: Vec<String>,
    notice: Option<Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/telegram").await?;
    let owner_code = telegram::owner_code(&state.db).await?;
    let settings = store::telegram::get(&state.db).await?;
    let owner_link = (!settings.bot_name.is_empty())
        .then(|| format!("https://t.me/{}?start={owner_code}", settings.bot_name));
    let none = p.t("telegram.none").to_owned();
    let remind_days = (0..=28)
        .map(|d| HourChoice {
            value: d,
            label: if d == 0 { none.clone() } else { d.to_string() },
            selected: d == settings.remind_day,
        })
        .collect();
    let summary_hours = (-1..=23)
        .map(|h| HourChoice {
            value: h,
            label: if h < 0 {
                none.clone()
            } else {
                format!("{h:02}:00")
            },
            selected: h == settings.summary_hour,
        })
        .collect();
    let (waiting, sent, last_error) =
        store::telegram::outbox_status(&state.db, MAX_ATTEMPTS).await?;
    render(TelegramPage {
        p,
        tab: "telegram",
        settings,
        owner_code,
        owner_link,
        remind_days,
        summary_hours,
        waiting,
        sent,
        last_error,
        errors,
        notice,
    })
}

pub async fn show(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let notice = query.notice(user.language);
    telegram_page(&state, &user, vec![], notice).await
}

#[derive(Deserialize)]
pub struct TelegramForm {
    /// Empty keeps the saved token.
    #[serde(default)]
    token: String,
    #[serde(default)]
    enabled: Option<String>,
    #[serde(default)]
    notify_absence: Option<String>,
    #[serde(default)]
    notify_payment: Option<String>,
    remind_day: String,
    summary_hour: String,
}

/// A bot token from @BotFather looks like `123456789:AAE...`.
fn looks_like_token(token: &str) -> bool {
    let Some((id, secret)) = token.split_once(':') else {
        return false;
    };
    !id.is_empty()
        && id.chars().all(|c| c.is_ascii_digit())
        && secret.len() >= 20
        && secret
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub async fn save(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<TelegramForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let mut settings = store::telegram::get(&state.db).await?;
    let mut errors = vec![];
    let token = form.token.trim();
    if !token.is_empty() {
        if looks_like_token(token) {
            if token != settings.token {
                settings.token = token.to_owned();
                settings.bot_name.clear();
                store::telegram::set_bot_name(&state.db, "").await?;
            }
        } else {
            errors.push(i18n::get(lang, "telegram.err_token").to_owned());
        }
    }
    let remind_day = crate::format::parse_int(&form.remind_day, 0, 28);
    let summary_hour = crate::format::parse_int(&form.summary_hour, -1, 23);
    if remind_day.is_none() || summary_hour.is_none() {
        errors.push(i18n::get(lang, "notice.check_form").to_owned());
    }
    settings.enabled = ticked(&form.enabled);
    if settings.enabled && settings.token.is_empty() {
        errors.push(i18n::get(lang, "telegram.err_no_token").to_owned());
    }
    if !errors.is_empty() {
        return telegram_page(&state, &user, errors, None).await;
    }
    settings.notify_absence = ticked(&form.notify_absence);
    settings.notify_payment = ticked(&form.notify_payment);
    settings.remind_day = remind_day.unwrap_or(5);
    settings.summary_hour = summary_hour.unwrap_or(20);
    store::telegram::save(&state.db, &settings).await?;
    let details = if settings.enabled { "on" } else { "off" };
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "telegram.saved",
        details,
    )
    .await?;
    Ok(redirect_ok("/settings/telegram", "saved"))
}

/// Asks Telegram who the bot is: proves the token works and learns the bot's @name.
pub async fn test(
    State(state): State<AppState>,
    RequireOwner(_user): RequireOwner,
) -> AppResult<Response> {
    let settings = store::telegram::get(&state.db).await?;
    if settings.token.is_empty() {
        return Ok(redirect_err("/settings/telegram", "tg_token_bad"));
    }
    let token = settings.token.clone();
    match tokio::task::spawn_blocking(move || telegram::api::get_me(&token)).await? {
        Ok(name) => {
            store::telegram::set_bot_name(&state.db, &name).await?;
            Ok(redirect_ok("/settings/telegram", "tg_token_ok"))
        }
        Err(err) => {
            tracing::warn!("telegram: the token did not work: {err}");
            Ok(redirect_err("/settings/telegram", "tg_token_bad"))
        }
    }
}

// ---------------------------------------------------------------------------------- the student card

/// The Telegram part of a student card: the code parents send to the bot.
pub struct StudentTelegram {
    pub code: String,
    /// `https://t.me/<bot>?start=<code>` once the bot's name is known.
    pub link: Option<String>,
    pub qr_svg: String,
    pub linked: usize,
}

/// `None` while no bot is set up (the card then says nothing about Telegram).
pub async fn for_student(state: &AppState, student_id: i64) -> AppResult<Option<StudentTelegram>> {
    let settings = store::telegram::get(&state.db).await?;
    if settings.token.is_empty() {
        return Ok(None);
    }
    let code = telegram::student_code(&state.db, student_id).await?;
    let link = (!settings.bot_name.is_empty())
        .then(|| format!("https://t.me/{}?start={code}", settings.bot_name));
    let qr_svg = link.as_deref().map(super::qr_svg).unwrap_or_default();
    let linked = store::telegram::chats_of(&state.db, student_id)
        .await?
        .len();
    Ok(Some(StudentTelegram {
        code,
        link,
        qr_svg,
        linked,
    }))
}

/// Stops all Telegram messages about a student (for example a parent's lost phone).
pub async fn unlink_student(
    State(state): State<AppState>,
    RequireStaff(user): RequireStaff,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    let Some(student) = store::students::get(&state.db, id).await? else {
        return not_found_page(&state, &user).await;
    };
    store::telegram::unlink_student(&state.db, id).await?;
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "telegram.unlinked",
        &student.full_name,
    )
    .await?;
    Ok(redirect_ok(&format!("/students/{id}"), "tg_unlinked"))
}

#[cfg(test)]
mod tests {
    use super::looks_like_token;

    #[test]
    fn bot_tokens() {
        assert!(looks_like_token(
            "123456789:AAEhBP0av28kKhRd7ZbCb_SW-xyz12345"
        ));
        assert!(!looks_like_token("hello"));
        assert!(!looks_like_token("12345:short"));
        assert!(!looks_like_token("abc:AAEhBP0av28kKhRd7ZbCb_SW-xyz12345"));
        assert!(!looks_like_token("123:AAEhBP0av28kKhRd7ZbCb SW-xyz12345"));
    }
}
