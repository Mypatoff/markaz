-- Phase 3: centre-wide days off, lessons and attendance marks.

-- A day the whole centre is closed (Navruz, Independence Day...). No lessons are planned on it.
CREATE TABLE days_off (
    day    TEXT PRIMARY KEY,
    reason TEXT NOT NULL DEFAULT ''
);

-- A lesson row is made when its attendance is first saved, when it is cancelled, or for an extra
-- (make-up) lesson. The time is copied from the group, so later schedule changes do not rewrite
-- the past. One lesson per group per day.
CREATE TABLE lessons (
    id             INTEGER PRIMARY KEY,
    group_id       INTEGER NOT NULL REFERENCES study_groups (id),
    day            TEXT    NOT NULL,
    start_minute   INTEGER NOT NULL CHECK (start_minute BETWEEN 0 AND 1439),
    length_minutes INTEGER NOT NULL CHECK (length_minutes BETWEEN 15 AND 480),
    extra          INTEGER NOT NULL DEFAULT 0 CHECK (extra IN (0, 1)),
    cancelled      INTEGER NOT NULL DEFAULT 0 CHECK (cancelled IN (0, 1)),
    created_at     INTEGER NOT NULL,
    UNIQUE (group_id, day)
);
CREATE INDEX lessons_day ON lessons (day);

CREATE TABLE attendance (
    lesson_id  INTEGER NOT NULL REFERENCES lessons (id),
    student_id INTEGER NOT NULL REFERENCES students (id),
    status     TEXT    NOT NULL CHECK (status IN ('present', 'absent', 'late', 'excused')),
    marked_by  INTEGER REFERENCES users (id),
    marked_at  INTEGER NOT NULL,
    PRIMARY KEY (lesson_id, student_id)
);
CREATE INDEX attendance_student ON attendance (student_id);
