//! Study groups: which course, teacher and room, when they meet, and the monthly price.

use sqlx::SqlitePool;
use time::Date;

use crate::schedule::{Slot, Weekdays};

#[derive(Clone, Copy, Debug, PartialEq, Eq, sqlx::Type)]
#[sqlx(rename_all = "lowercase")]
pub enum GroupStatus {
    Active,
    Finished,
}

impl GroupStatus {
    pub fn code(self) -> &'static str {
        match self {
            GroupStatus::Active => "active",
            GroupStatus::Finished => "finished",
        }
    }

    pub fn from_code(code: &str) -> Option<GroupStatus> {
        match code {
            "active" => Some(GroupStatus::Active),
            "finished" => Some(GroupStatus::Finished),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Group {
    pub id: i64,
    pub name: String,
    pub course_id: i64,
    pub course_name: String,
    pub teacher_id: i64,
    pub teacher_name: String,
    pub room_id: i64,
    pub room_name: String,
    pub monthly_price: i64,
    pub weekdays: i64,
    pub start_minute: i64,
    pub length_minutes: i64,
    pub start_date: Date,
    pub end_date: Option<Date>,
    pub status: GroupStatus,
    /// Students in the group now or joining later (not those who already left).
    pub student_count: i64,
}

impl Group {
    pub fn is_active(&self) -> bool {
        self.status == GroupStatus::Active
    }

    pub fn meets_on(&self, day: u8) -> bool {
        Weekdays::from_bits(self.weekdays).is_some_and(|w| w.has_day(day))
    }

    /// When the group meets (`None` only if the stored weekdays were broken).
    pub fn slot(&self) -> Option<Slot> {
        Some(Slot {
            weekdays: Weekdays::from_bits(self.weekdays)?,
            start_minute: self.start_minute,
            length_minutes: self.length_minutes,
            start_date: self.start_date,
            end_date: self.end_date,
        })
    }

    /// The group has a lesson on `date` by its timetable (active, right weekday, within its dates).
    pub fn has_lesson_on(&self, date: Date) -> bool {
        self.is_active() && self.slot().is_some_and(|s| s.meets_on(date))
    }

    /// The group as the group form would save it (to check clashes before a change).
    pub fn input(&self) -> Option<GroupInput> {
        Some(GroupInput {
            name: self.name.clone(),
            course_id: self.course_id,
            teacher_id: self.teacher_id,
            room_id: self.room_id,
            monthly_price: self.monthly_price,
            weekdays: Weekdays::from_bits(self.weekdays)?,
            start_minute: self.start_minute,
            length_minutes: self.length_minutes,
            start_date: self.start_date,
            end_date: self.end_date,
            status: self.status,
        })
    }
}

/// What the group form saves.
pub struct GroupInput {
    pub name: String,
    pub course_id: i64,
    pub teacher_id: i64,
    pub room_id: i64,
    pub monthly_price: i64,
    pub weekdays: Weekdays,
    pub start_minute: i64,
    pub length_minutes: i64,
    pub start_date: Date,
    pub end_date: Option<Date>,
    pub status: GroupStatus,
}

impl GroupInput {
    pub fn slot(&self) -> Slot {
        Slot {
            weekdays: self.weekdays,
            start_minute: self.start_minute,
            length_minutes: self.length_minutes,
            start_date: self.start_date,
            end_date: self.end_date,
        }
    }
}

/// Which groups to list; `None` means any.
#[derive(Default)]
pub struct Filter {
    pub status: Option<GroupStatus>,
    pub teacher_id: Option<i64>,
    pub room_id: Option<i64>,
}

const SELECT: &str = "SELECT g.id, g.name, g.course_id, c.name AS course_name,
        g.teacher_id, t.full_name AS teacher_name, g.room_id, r.name AS room_name,
        g.monthly_price, g.weekdays, g.start_minute, g.length_minutes, g.start_date, g.end_date,
        g.status,
        (SELECT COUNT(*) FROM enrollments e
          WHERE e.group_id = g.id AND (e.left_on IS NULL OR e.left_on >= ?)) AS student_count
     FROM study_groups g
     JOIN courses c ON c.id = g.course_id
     JOIN teachers t ON t.id = g.teacher_id
     JOIN rooms r ON r.id = g.room_id";

/// Groups matching `filter`, active ones first, by name.
pub async fn list(db: &SqlitePool, filter: &Filter, today: Date) -> sqlx::Result<Vec<Group>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT}
         WHERE (? IS NULL OR g.status = ?)
           AND (? IS NULL OR g.teacher_id = ?)
           AND (? IS NULL OR g.room_id = ?)
         ORDER BY g.status = 'finished', g.name COLLATE NOCASE"
    )))
    .bind(today)
    .bind(filter.status)
    .bind(filter.status)
    .bind(filter.teacher_id)
    .bind(filter.teacher_id)
    .bind(filter.room_id)
    .bind(filter.room_id)
    .fetch_all(db)
    .await
}

pub async fn get(db: &SqlitePool, id: i64, today: Date) -> sqlx::Result<Option<Group>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE g.id = ?")))
        .bind(today)
        .bind(id)
        .fetch_optional(db)
        .await
}

pub async fn create(db: &SqlitePool, g: &GroupInput, now: i64) -> sqlx::Result<i64> {
    let result = sqlx::query(
        "INSERT INTO study_groups (name, course_id, teacher_id, room_id, monthly_price, weekdays,
             start_minute, length_minutes, start_date, end_date, status, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&g.name)
    .bind(g.course_id)
    .bind(g.teacher_id)
    .bind(g.room_id)
    .bind(g.monthly_price)
    .bind(g.weekdays.bits())
    .bind(g.start_minute)
    .bind(g.length_minutes)
    .bind(g.start_date)
    .bind(g.end_date)
    .bind(g.status)
    .bind(now)
    .execute(db)
    .await?;
    Ok(result.last_insert_rowid())
}

pub async fn update(db: &SqlitePool, id: i64, g: &GroupInput) -> sqlx::Result<()> {
    sqlx::query(
        "UPDATE study_groups SET name = ?, course_id = ?, teacher_id = ?, room_id = ?,
             monthly_price = ?, weekdays = ?, start_minute = ?, length_minutes = ?,
             start_date = ?, end_date = ?, status = ?
         WHERE id = ?",
    )
    .bind(&g.name)
    .bind(g.course_id)
    .bind(g.teacher_id)
    .bind(g.room_id)
    .bind(g.monthly_price)
    .bind(g.weekdays.bits())
    .bind(g.start_minute)
    .bind(g.length_minutes)
    .bind(g.start_date)
    .bind(g.end_date)
    .bind(g.status)
    .bind(id)
    .execute(db)
    .await?;
    Ok(())
}

/// Gives the group another teacher (check `clashes` first).
pub async fn set_teacher(db: &SqlitePool, id: i64, teacher_id: i64) -> sqlx::Result<()> {
    sqlx::query("UPDATE study_groups SET teacher_id = ? WHERE id = ?")
        .bind(teacher_id)
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Another active group that would meet at the same time in the same room or with the same
/// teacher.
pub struct Clash {
    pub group_name: String,
    pub same_room: bool,
    pub same_teacher: bool,
}

/// The clashes `g` would have. `except` is the group being edited (it cannot clash with itself).
/// Finished groups never clash.
pub async fn clashes(
    db: &SqlitePool,
    g: &GroupInput,
    except: Option<i64>,
    today: Date,
) -> sqlx::Result<Vec<Clash>> {
    if g.status == GroupStatus::Finished {
        return Ok(vec![]);
    }
    let others = list(
        db,
        &Filter {
            status: Some(GroupStatus::Active),
            ..Filter::default()
        },
        today,
    )
    .await?;
    let slot = g.slot();
    let mut found = vec![];
    for other in others {
        if Some(other.id) == except {
            continue;
        }
        let same_room = other.room_id == g.room_id;
        let same_teacher = other.teacher_id == g.teacher_id;
        if !same_room && !same_teacher {
            continue;
        }
        let Some(other_slot) = other.slot() else {
            continue;
        };
        if slot.clashes_with(&other_slot) {
            found.push(Clash {
                group_name: other.name,
                same_room,
                same_teacher,
            });
        }
    }
    Ok(found)
}
