//! The centre's public website at "/": what it teaches, live numbers, where it is and how to reach
//! it. Visitors see "Login" in the corner; logged-in staff see "Dashboard" (teachers: "My lessons").
//! The owner writes the texts and chooses what is shown on Settings > Website.

use askama::Template;
use axum::extract::{Form, Multipart, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::cookie::CookieJar;
use serde::Deserialize;

use super::{Notice, NoticeQuery, Page, optional_user, redirect_err, redirect_ok, render, ticked};
use crate::auth::{CurrentUser, RequireOwner, Role};
use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::state::AppState;
use crate::store::groups::{Filter, GroupStatus};
use crate::store::images::{self, SLIDE_PHOTOS};
use crate::store::website::{BRANDS, Item, Website, brand_or_default, parse_items};
use crate::{audit, format, store};

// ---------------------------------------------------------------------------------- the public page

/// One group of a course, as the website shows it.
pub struct SiteGroup {
    pub days: String,
    pub time: String,
    pub teacher: String,
}

pub struct SiteCourse {
    pub name: String,
    pub price: i64,
    pub groups: Vec<SiteGroup>,
    /// Which of the four colour themes its card uses.
    pub theme: usize,
}

impl SiteCourse {
    /// The first letter, shown big on the card.
    pub fn initial(&self) -> String {
        self.name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default()
    }
}

/// One slide of the moving banner at the top.
pub struct Slide {
    /// `01`, `02`...
    pub number: String,
    pub title: String,
    pub text: String,
    /// Which of the four backgrounds (colour and picture) it has.
    pub theme: usize,
    /// The centre's own photo for this slide (instead of the drawing), if uploaded.
    pub photo: Option<String>,
}

/// How many slide and card themes there are (they repeat after this).
const THEMES: usize = 4;

pub struct SiteTeacher {
    pub name: String,
    pub courses: String,
}

/// The live numbers in the "about us" strip.
pub struct Stats {
    pub students: i64,
    pub groups: usize,
    pub teachers: usize,
    pub courses: usize,
}

#[derive(Template)]
#[template(path = "public/home.html")]
struct HomePage {
    p: Page,
    site: Website,
    stats: Stats,
    courses: Vec<SiteCourse>,
    teachers: Vec<SiteTeacher>,
    /// Where "Open in the map" goes (the owner's link, or a search for the address).
    map_link: Option<String>,
    phones: Vec<PhoneLink>,
    slides: Vec<Slide>,
    results: Vec<Item>,
    testimonials: Vec<Item>,
    faq: Vec<Item>,
}

/// A section's items: the owner's own lines, or (while samples are on) the sample text in the
/// visitor's language, or nothing (the section is then not shown).
fn section(own: &str, sample_key: &str, site: &Website, lang: Lang) -> Vec<Item> {
    if !own.trim().is_empty() {
        parse_items(own)
    } else if site.show_samples {
        parse_items(i18n::get(lang, sample_key))
    } else {
        vec![]
    }
}

/// A phone number as written, and its `tel:` address.
pub struct PhoneLink {
    pub text: String,
    pub href: String,
}

impl HomePage {
    /// The website's colour (a class `brand-<name>` in site.css).
    fn brand(&self) -> &'static str {
        brand_or_default(&self.site.brand)
    }

    /// The numbers worth showing (a zero would only look empty).
    fn stat_items(&self) -> Vec<(i64, &'static str)> {
        [
            (self.stats.students, "site.stat_students"),
            (self.stats.courses as i64, "site.stat_courses"),
            (self.stats.groups as i64, "site.stat_groups"),
            (self.stats.teachers as i64, "site.stat_teachers"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, key)| (n, self.p.t(key)))
        .collect()
    }

    fn tagline(&self) -> &str {
        if self.site.tagline.is_empty() {
            self.p.t("site.default_tagline")
        } else {
            &self.site.tagline
        }
    }

    /// The corner button: "Dashboard" for the desk, "My lessons" for teachers, else "Login".
    fn account_link(&self) -> (&'static str, &'static str) {
        match self.p.user.as_ref().map(|u| u.role) {
            Some(Role::Owner | Role::Reception) => ("/dashboard", self.p.t("site.dashboard")),
            Some(Role::Teacher) => ("/t", self.p.t("site.my_lessons")),
            Some(Role::Student) => ("/me", self.p.t("site.my_page")),
            None => ("/login", self.p.t("login.submit")),
        }
    }

    fn account_href(&self) -> &'static str {
        self.account_link().0
    }

    fn account_label(&self) -> &'static str {
        self.account_link().1
    }

    fn has_contacts(&self) -> bool {
        !self.site.address.is_empty()
            || !self.phones.is_empty()
            || !self.site.hours.is_empty()
            || !self.site.telegram_url.is_empty()
            || !self.site.instagram_url.is_empty()
    }
}

/// `+998 90 123-45-67` -> `+998901234567`, for `tel:` links.
fn tel_href(phone: &str) -> String {
    phone
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect()
}

/// Percent-encodes text for a URL query (`Tashkent, Chilonzor 5` -> `Tashkent%2C%20Chilonzor%205`).
fn query_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub async fn home(State(state): State<AppState>, jar: CookieJar) -> AppResult<Response> {
    // Before the first-run setup there is no centre to show.
    if store::settings::get(&state.db).await?.is_none() {
        return Ok(Redirect::to("/setup").into_response());
    }
    let user = optional_user(&state, &jar).await?;
    let site = store::website::get(&state.db).await?;
    if !site.published && user.is_none() {
        return Ok(Redirect::to("/login").into_response());
    }
    let p = match &user {
        Some(user) => Page::for_user(&state, user, "", "/").await?,
        None => Page::public(&state, &jar, "/").await?,
    };

    let filter = Filter {
        status: Some(GroupStatus::Active),
        ..Filter::default()
    };
    let mut groups = store::groups::list(&state.db, &filter, p.today).await?;
    groups.retain(|g| g.end_date.is_none_or(|end| end >= p.today));
    groups.sort_by_key(|g| g.start_minute);
    let courses: Vec<SiteCourse> = store::courses::list(&state.db)
        .await?
        .into_iter()
        .filter(|c| c.active)
        .enumerate()
        .map(|(i, c)| SiteCourse {
            theme: i % THEMES,
            groups: groups
                .iter()
                .filter(|g| g.course_id == c.id)
                .map(|g| SiteGroup {
                    days: p.days(&g.weekdays),
                    time: p.time_range(&g.start_minute, &g.length_minutes),
                    teacher: g.teacher_name.clone(),
                })
                .collect(),
            name: c.name,
            price: c.default_price,
        })
        .collect();
    let teachers: Vec<SiteTeacher> = store::teachers::list(&state.db)
        .await?
        .into_iter()
        .filter(|t| t.active)
        .map(|t| {
            let mut taught: Vec<&str> = groups
                .iter()
                .filter(|g| g.teacher_id == t.id)
                .map(|g| g.course_name.as_str())
                .collect();
            taught.sort();
            taught.dedup();
            SiteTeacher {
                courses: taught.join(", "),
                name: t.full_name,
            }
        })
        .collect();
    let stats = Stats {
        students: store::reports::active_students_on(&state.db, p.today).await?,
        groups: groups.len(),
        teachers: teachers.iter().filter(|t| !t.courses.is_empty()).count(),
        courses: courses.len(),
    };
    let map_link = if !site.map_url.is_empty() {
        Some(site.map_url.clone())
    } else if !site.address.is_empty() {
        Some(format!(
            "https://www.google.com/maps/search/?api=1&query={}",
            query_encode(&format!("{}, {}", p.centre, site.address))
        ))
    } else {
        None
    };
    let phones = site
        .phone_list()
        .into_iter()
        .map(|text| PhoneLink {
            href: format!("tel:{}", tel_href(text)),
            text: text.to_owned(),
        })
        .collect();
    let lang = p.lang;
    let versions = images::versions(&state.db).await?;
    let photo = |i: usize| {
        (i < SLIDE_PHOTOS)
            .then(|| images::url(&versions, &format!("slide{}", i + 1)))
            .flatten()
    };
    // The banner shows the "why choose us" points; with none, one slide with the centre's name.
    let mut slides: Vec<Slide> = section(&site.advantages, "site.sample.advantages", &site, lang)
        .into_iter()
        .enumerate()
        .map(|(i, item)| Slide {
            number: format!("{:02}", i + 1),
            title: item.head,
            text: item.body,
            theme: i % THEMES,
            photo: photo(i),
        })
        .collect();
    if slides.is_empty() {
        slides.push(Slide {
            number: String::new(),
            title: p.centre.clone(),
            text: if site.tagline.is_empty() {
                p.t("site.default_tagline").to_owned()
            } else {
                site.tagline.clone()
            },
            theme: 0,
            photo: photo(0),
        });
    }
    render(HomePage {
        slides,
        results: section(&site.results, "site.sample.results", &site, lang),
        testimonials: section(&site.testimonials, "site.sample.testimonials", &site, lang),
        faq: section(&site.faq, "site.sample.faq", &site, lang),
        p,
        site,
        stats,
        courses,
        teachers,
        map_link,
        phones,
    })
}

// ---------------------------------------------------------------------------------- Settings > Website

#[derive(Deserialize, Default)]
pub struct WebsiteForm {
    #[serde(default)]
    published: Option<String>,
    #[serde(default)]
    tagline: String,
    #[serde(default)]
    about: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    map_url: String,
    #[serde(default)]
    phones: String,
    #[serde(default)]
    hours: String,
    #[serde(default)]
    telegram_url: String,
    #[serde(default)]
    instagram_url: String,
    #[serde(default)]
    show_stats: Option<String>,
    #[serde(default)]
    show_prices: Option<String>,
    #[serde(default)]
    show_teachers: Option<String>,
    #[serde(default)]
    advantages: String,
    #[serde(default)]
    results: String,
    #[serde(default)]
    testimonials: String,
    #[serde(default)]
    faq: String,
    #[serde(default)]
    show_samples: Option<String>,
    #[serde(default)]
    brand: String,
}

/// One picture the owner can upload on Settings > Website.
pub struct ImageSlot {
    pub name: &'static str,
    pub label: String,
    /// The current picture, if there is one.
    pub url: Option<String>,
}

/// One colour the website can have.
pub struct BrandOption {
    pub code: &'static str,
    pub label: &'static str,
    pub checked: bool,
}

#[derive(Template)]
#[template(path = "centre/website.html")]
struct WebsitePage {
    p: Page,
    tab: &'static str,
    site: Website,
    errors: Vec<String>,
    notice: Option<Notice>,
    brands: Vec<BrandOption>,
    images: Vec<ImageSlot>,
}

async fn website_page(
    state: &AppState,
    user: &CurrentUser,
    site: Website,
    errors: Vec<String>,
    notice: Option<Notice>,
) -> AppResult<Response> {
    let p = Page::for_user(state, user, "settings", "/settings/website").await?;
    let brand = brand_or_default(&site.brand);
    let brands = BRANDS
        .iter()
        .map(|&code| BrandOption {
            code,
            label: p.t(&format!("site.brand_{code}")),
            checked: code == brand,
        })
        .collect();
    let versions = images::versions(&state.db).await?;
    let images = images::NAMES
        .iter()
        .enumerate()
        .map(|(i, &name)| ImageSlot {
            name,
            label: if name == "logo" {
                p.t("site.logo").to_owned()
            } else {
                p.t_with("site.slide_photo", "n", &i.to_string())
            },
            url: images::url(&versions, name),
        })
        .collect();
    render(WebsitePage {
        p,
        tab: "website",
        site,
        errors,
        notice,
        brands,
        images,
    })
}

pub async fn settings(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Query(query): Query<NoticeQuery>,
) -> AppResult<Response> {
    let site = store::website::get(&state.db).await?;
    let notice = query.notice(user.language);
    website_page(&state, &user, site, vec![], notice).await
}

/// A link the owner typed: empty, or `https://...` (no other kinds of links on the public page).
fn check_link(text: &str) -> Option<String> {
    let text = text.trim();
    (text.is_empty()
        || (text.starts_with("https://")
            && text.len() <= 300
            && !text.contains(char::is_whitespace)))
    .then(|| text.to_owned())
}

fn limited(text: &str, max: usize, errors: &mut Vec<String>, lang: Lang) -> String {
    let text = text.trim();
    if text.chars().count() > max {
        let message = i18n::get(lang, "common.err_too_long").to_owned();
        if !errors.contains(&message) {
            errors.push(message);
        }
    }
    text.chars().take(max).collect()
}

pub async fn save(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Form(form): Form<WebsiteForm>,
) -> AppResult<Response> {
    let lang = user.language;
    let mut errors = vec![];
    let mut links = vec![];
    for text in [&form.map_url, &form.telegram_url, &form.instagram_url] {
        match check_link(text) {
            Some(link) => links.push(link),
            None => {
                links.push(text.trim().to_owned());
                let message = i18n::get(lang, "site.err_link").to_owned();
                if !errors.contains(&message) {
                    errors.push(message);
                }
            }
        }
    }
    let phones: Vec<String> = form
        .phones
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect();
    if phones.len() > 5 || phones.iter().any(|ph| format::clean_phone(ph).is_none()) {
        errors.push(i18n::get(lang, "common.err_phone").to_owned());
    }
    let site = Website {
        published: ticked(&form.published),
        tagline: limited(&form.tagline, 150, &mut errors, lang),
        about: limited(&form.about, 2000, &mut errors, lang),
        address: limited(&form.address, 200, &mut errors, lang),
        map_url: links[0].clone(),
        phones: phones.join("\n"),
        hours: limited(&form.hours, 200, &mut errors, lang),
        telegram_url: links[1].clone(),
        instagram_url: links[2].clone(),
        show_stats: ticked(&form.show_stats),
        show_prices: ticked(&form.show_prices),
        show_teachers: ticked(&form.show_teachers),
        advantages: limited(&form.advantages, 3000, &mut errors, lang),
        results: limited(&form.results, 3000, &mut errors, lang),
        testimonials: limited(&form.testimonials, 3000, &mut errors, lang),
        faq: limited(&form.faq, 3000, &mut errors, lang),
        show_samples: ticked(&form.show_samples),
        brand: brand_or_default(&form.brand).to_owned(),
    };
    if !errors.is_empty() {
        return website_page(&state, &user, site, errors, None).await;
    }
    store::website::save(&state.db, &site).await?;
    let details = if site.published {
        "published"
    } else {
        "hidden"
    };
    audit::record(
        &state.db,
        state.now_unix(),
        Some(user.id),
        "website.saved",
        details,
    )
    .await?;
    Ok(redirect_ok("/settings/website", "saved"))
}

// ---------------------------------------------------------------------------------- pictures

/// An uploaded picture, for anyone (the logo and banner photos are on the public website).
pub async fn image(State(state): State<AppState>, Path(name): Path<String>) -> AppResult<Response> {
    if !images::NAMES.contains(&name.as_str()) {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    let Some(image) = images::get(&state.db, &name).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    Ok((
        [
            (header::CONTENT_TYPE, image.content_type),
            // The address changes with the picture (`?v=`), so browsers may keep it.
            (header::CACHE_CONTROL, "public, max-age=31536000".to_owned()),
        ],
        image.data,
    )
        .into_response())
}

/// Uploads the logo or a banner photo (PNG, JPEG or WebP, at most 2 MB).
pub async fn upload_image(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(name): Path<String>,
    mut multipart: Multipart,
) -> AppResult<Response> {
    if !images::NAMES.contains(&name.as_str()) {
        return Ok(redirect_err("/settings/website", "image_bad"));
    }
    let mut bytes = None;
    while let Ok(Some(field)) = multipart.next_field().await {
        if field.name() == Some("file") {
            bytes = field.bytes().await.ok();
        }
    }
    let Some(bytes) = bytes.filter(|b| !b.is_empty() && b.len() <= images::MAX_BYTES) else {
        return Ok(redirect_err("/settings/website", "image_bad"));
    };
    let Some(content_type) = images::sniff(&bytes) else {
        return Ok(redirect_err("/settings/website", "image_bad"));
    };
    let now = state.now_unix();
    images::put(&state.db, &name, content_type, &bytes, now).await?;
    audit::record(&state.db, now, Some(user.id), "image.saved", &name).await?;
    Ok(redirect_ok("/settings/website", "image_saved"))
}

pub async fn remove_image(
    State(state): State<AppState>,
    RequireOwner(user): RequireOwner,
    Path(name): Path<String>,
) -> AppResult<Response> {
    if images::NAMES.contains(&name.as_str()) {
        images::delete(&state.db, &name).await?;
        audit::record(
            &state.db,
            state.now_unix(),
            Some(user.id),
            "image.removed",
            &name,
        )
        .await?;
    }
    Ok(redirect_ok("/settings/website", "image_removed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_must_be_https() {
        assert_eq!(check_link(""), Some(String::new()));
        assert_eq!(
            check_link(" https://t.me/ziyo "),
            Some("https://t.me/ziyo".to_owned())
        );
        assert_eq!(check_link("http://t.me/ziyo"), None);
        assert_eq!(check_link("javascript:alert(1)"), None);
        assert_eq!(check_link("https://a b"), None);
    }

    #[test]
    fn phone_and_map_links() {
        assert_eq!(tel_href("+998 90 123-45-67"), "+998901234567");
        assert_eq!(
            query_encode("Toshkent, Chilonzor 5"),
            "Toshkent%2C%20Chilonzor%205"
        );
        assert_eq!(query_encode("o'quv"), "o%27quv");
    }
}
