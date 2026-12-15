//! The error a handler returns when something unexpected fails (database, template...).
//! The person sees a short message; the details go to the log.

use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use crate::i18n::{self, Lang};

pub struct AppError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for AppError {
    fn from(err: E) -> Self {
        AppError(err.into())
    }
}

impl AppError {
    /// The error inside, for code outside the web pages (the Telegram summary).
    pub fn into_inner(self) -> anyhow::Error {
        self.0
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        tracing::error!("{:#}", self.0);
        // No request context here, so the message is shown in all three languages.
        let lines: Vec<&str> = Lang::ALL
            .iter()
            .map(|&lang| i18n::get(lang, "error.server"))
            .collect();
        let body = format!(
            "<!doctype html><meta charset=\"utf-8\"><title>500</title><p>{}</p>",
            lines.join("<br>")
        );
        (StatusCode::INTERNAL_SERVER_ERROR, Html(body)).into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
