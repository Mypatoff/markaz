-- no-transaction
-- Logins for students, logins the program makes up, and teachers taking payments.
--
-- SQLite cannot change a CHECK rule, so `users` is rebuilt the way SQLite's documentation says
-- (https://sqlite.org/lang_altertable.html#otheralter): foreign keys off, new table, copy, drop,
-- rename, all in one transaction. That is why this file runs outside sqlx's own transaction
-- (the first line): `PRAGMA foreign_keys` does nothing inside a transaction. Ids stay the same, so
-- sessions, payments and the audit log still point at the right people.

PRAGMA foreign_keys = OFF;

BEGIN;

CREATE TABLE users_new (
    id               INTEGER PRIMARY KEY,
    full_name        TEXT    NOT NULL,
    login            TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    password_hash    TEXT    NOT NULL,
    role             TEXT    NOT NULL CHECK (role IN ('owner', 'reception', 'teacher', 'student')),
    language         TEXT    NOT NULL DEFAULT 'uz' CHECK (language IN ('uz', 'ru', 'en')),
    active           INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at       INTEGER NOT NULL,
    teacher_id       INTEGER REFERENCES teachers (id),
    -- For role 'student': which student (or their parent) logs in with it.
    student_id       INTEGER REFERENCES students (id),
    -- A password the program made up, kept readable so its slip can be printed again, until the
    -- person picks their own (then it is cleared). Never a password someone typed.
    starter_password TEXT,
    CHECK ((role = 'student') = (student_id IS NOT NULL))
);

INSERT INTO users_new (id, full_name, login, password_hash, role, language, active, created_at, teacher_id)
SELECT id, full_name, login, password_hash, role, language, active, created_at, teacher_id FROM users;

DROP TABLE users;
ALTER TABLE users_new RENAME TO users;

CREATE UNIQUE INDEX users_teacher ON users (teacher_id) WHERE teacher_id IS NOT NULL;
CREATE UNIQUE INDEX users_student ON users (student_id) WHERE student_id IS NOT NULL;

-- Teachers may record payments for their own groups' students from their phones (owner's choice).
ALTER TABLE settings ADD COLUMN teachers_take_payments INTEGER NOT NULL DEFAULT 1
    CHECK (teachers_take_payments IN (0, 1));

COMMIT;

PRAGMA foreign_keys = ON;
