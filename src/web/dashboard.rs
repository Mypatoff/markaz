//! The start page at the desk. Phase 5 fills it with today's numbers.

use askama::Template;
use axum::extract::State;
use axum::response::{IntoResponse, Redirect, Response};

use super::{Page, render};
use crate::auth::{CurrentUser, Role};
use crate::error::AppResult;
use crate::state::AppState;

#[derive(Template)]
#[template(path = "dashboard.html")]
struct DashboardPage {
    p: Page,
}

pub async fn show(State(state): State<AppState>, user: CurrentUser) -> AppResult<Response> {
    // Teachers have their own phone pages.
    if user.role == Role::Teacher {
        return Ok(Redirect::to("/t").into_response());
    }
    let p = Page::for_user(&state, &user, "dashboard", "/").await?;
    render(DashboardPage { p })
}
