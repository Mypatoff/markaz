//! Teachers' phone pages under `/t`. Phase 3 adds today's lessons and attendance.

use askama::Template;
use axum::extract::State;
use axum::response::Response;

use super::{Page, render};
use crate::auth::RequireTeacher;
use crate::error::AppResult;
use crate::state::AppState;

#[derive(Template)]
#[template(path = "teacher/home.html")]
struct TeacherHome {
    p: Page,
}

pub async fn home(
    State(state): State<AppState>,
    RequireTeacher(user): RequireTeacher,
) -> AppResult<Response> {
    let p = Page::for_user(&state, &user, "teacher", "/t").await?;
    render(TeacherHome { p })
}
