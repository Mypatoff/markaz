-- Phase 7: messages to parents and the owner through the centre's own Telegram bot.

-- Exactly one row. The bot is off until the owner pastes its token from @BotFather.
CREATE TABLE telegram (
    id             INTEGER PRIMARY KEY CHECK (id = 1),
    token          TEXT    NOT NULL DEFAULT '',
    enabled        INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    -- The bot's @name, filled when the token is checked.
    bot_name       TEXT    NOT NULL DEFAULT '',
    notify_absence INTEGER NOT NULL DEFAULT 1 CHECK (notify_absence IN (0, 1)),
    notify_payment INTEGER NOT NULL DEFAULT 1 CHECK (notify_payment IN (0, 1)),
    -- Day of the month for the debt reminder (0 = no reminders).
    remind_day     INTEGER NOT NULL DEFAULT 5 CHECK (remind_day BETWEEN 0 AND 28),
    -- Hour of the owner's evening summary (-1 = none).
    summary_hour   INTEGER NOT NULL DEFAULT 20 CHECK (summary_hour BETWEEN -1 AND 23),
    -- The owner sends "/start <owner_code>" to the bot to get the summaries.
    owner_code     TEXT    NOT NULL DEFAULT '',
    owner_chat_id  INTEGER,
    -- getUpdates offset: the next update the bot has not seen.
    next_update    INTEGER NOT NULL DEFAULT 0
);
INSERT INTO telegram (id) VALUES (1);

-- The code a parent sends to the bot ("/start <code>") to get messages about this student.
ALTER TABLE students ADD COLUMN link_code TEXT;
CREATE UNIQUE INDEX students_link_code ON students (link_code) WHERE link_code IS NOT NULL;

-- A Telegram chat (a parent, or the student) that gets messages about a student.
CREATE TABLE telegram_links (
    chat_id    INTEGER NOT NULL,
    student_id INTEGER NOT NULL REFERENCES students (id),
    linked_at  INTEGER NOT NULL,
    PRIMARY KEY (chat_id, student_id)
);
CREATE INDEX telegram_links_student ON telegram_links (student_id);

-- Messages waiting to be sent (and sent ones, for the record). dedupe_key keeps one event from being
-- sent twice (attendance saved again, the reminder job running every hour...).
CREATE TABLE outbox (
    id         INTEGER PRIMARY KEY,
    chat_id    INTEGER NOT NULL,
    text       TEXT    NOT NULL,
    dedupe_key TEXT    NOT NULL,
    created_at INTEGER NOT NULL,
    send_after INTEGER NOT NULL,
    attempts   INTEGER NOT NULL DEFAULT 0,
    sent_at    INTEGER,
    last_error TEXT    NOT NULL DEFAULT '',
    UNIQUE (dedupe_key, chat_id)
);
CREATE INDEX outbox_waiting ON outbox (sent_at, send_after);
