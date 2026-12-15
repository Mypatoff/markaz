-- Phase 2: courses, rooms, teachers, groups, students and who is in which group.
-- Dates are TEXT 'YYYY-MM-DD'; times of day are minutes after midnight; money is whole so'm.

CREATE TABLE courses (
    id            INTEGER PRIMARY KEY,
    name          TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    default_price INTEGER NOT NULL CHECK (default_price >= 0),
    active        INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
);

CREATE TABLE rooms (
    id       INTEGER PRIMARY KEY,
    name     TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    capacity INTEGER NOT NULL DEFAULT 0 CHECK (capacity >= 0),
    active   INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1))
);

-- pay_kind 'percent': pay_value % of the payments collected for the teacher's groups.
-- pay_kind 'per_lesson': pay_value so'm for every lesson held.
CREATE TABLE teachers (
    id         INTEGER PRIMARY KEY,
    full_name  TEXT    NOT NULL,
    phone      TEXT    NOT NULL DEFAULT '',
    pay_kind   TEXT    NOT NULL DEFAULT 'percent' CHECK (pay_kind IN ('percent', 'per_lesson')),
    pay_value  INTEGER NOT NULL DEFAULT 0 CHECK (pay_value >= 0),
    active     INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at INTEGER NOT NULL,
    CHECK (pay_kind <> 'percent' OR pay_value <= 100)
);

-- A teacher can have one login (role 'teacher').
ALTER TABLE users ADD COLUMN teacher_id INTEGER REFERENCES teachers (id);
CREATE UNIQUE INDEX users_teacher ON users (teacher_id) WHERE teacher_id IS NOT NULL;

-- "groups" is an SQL keyword, hence study_groups.
-- weekdays: bit 0 = Monday ... bit 6 = Sunday.
CREATE TABLE study_groups (
    id             INTEGER PRIMARY KEY,
    name           TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    course_id      INTEGER NOT NULL REFERENCES courses (id),
    teacher_id     INTEGER NOT NULL REFERENCES teachers (id),
    room_id        INTEGER NOT NULL REFERENCES rooms (id),
    monthly_price  INTEGER NOT NULL CHECK (monthly_price >= 0),
    weekdays       INTEGER NOT NULL CHECK (weekdays BETWEEN 1 AND 127),
    start_minute   INTEGER NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    length_minutes INTEGER NOT NULL CHECK (length_minutes BETWEEN 15 AND 480),
    start_date     TEXT    NOT NULL,
    end_date       TEXT,
    status         TEXT    NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'finished')),
    created_at     INTEGER NOT NULL,
    CHECK (end_date IS NULL OR end_date >= start_date)
);

CREATE TABLE students (
    id           INTEGER PRIMARY KEY,
    full_name    TEXT    NOT NULL,
    phone        TEXT    NOT NULL DEFAULT '',
    parent_name  TEXT    NOT NULL DEFAULT '',
    parent_phone TEXT    NOT NULL DEFAULT '',
    note         TEXT    NOT NULL DEFAULT '',
    archived     INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1)),
    -- Lower-case names and phone digits, filled by the program, for searching.
    search_key   TEXT    NOT NULL DEFAULT '',
    created_at   INTEGER NOT NULL
);
CREATE INDEX students_name ON students (full_name);

-- joined_on: first day in the group. left_on: last day in the group (NULL while still in it).
-- A move on day D ends the old group on D - 1 and starts the new one on D.
CREATE TABLE enrollments (
    id             INTEGER PRIMARY KEY,
    student_id     INTEGER NOT NULL REFERENCES students (id),
    group_id       INTEGER NOT NULL REFERENCES study_groups (id),
    joined_on      TEXT    NOT NULL,
    left_on        TEXT,
    discount_kind  TEXT    NOT NULL DEFAULT 'none' CHECK (discount_kind IN ('none', 'percent', 'fixed')),
    discount_value INTEGER NOT NULL DEFAULT 0 CHECK (discount_value >= 0),
    created_at     INTEGER NOT NULL,
    CHECK (discount_kind <> 'percent' OR discount_value <= 100)
);
CREATE INDEX enrollments_student ON enrollments (student_id);
CREATE INDEX enrollments_group ON enrollments (group_id);
-- A student is in a group at most once at a time.
CREATE UNIQUE INDEX enrollments_current ON enrollments (student_id, group_id) WHERE left_on IS NULL;
