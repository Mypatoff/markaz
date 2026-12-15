-- Phase 4: what students owe (charges) and what they paid (payments). Whole so'm.

-- kind 'monthly': one per enrolment per month, made by the program. base_amount is the full month's
--   price after the discount when it was made; amount is what is owed for the lessons of that month
--   the student is in the group (the same as base_amount for a full month).
-- kind 'adjustment': made by the owner, positive (an extra charge) or negative (a discount), with a reason.
CREATE TABLE charges (
    id            INTEGER PRIMARY KEY,
    enrollment_id INTEGER NOT NULL REFERENCES enrollments (id),
    month         TEXT    NOT NULL,
    kind          TEXT    NOT NULL CHECK (kind IN ('monthly', 'adjustment')),
    base_amount   INTEGER NOT NULL DEFAULT 0,
    amount        INTEGER NOT NULL,
    reason        TEXT    NOT NULL DEFAULT '',
    created_by    INTEGER REFERENCES users (id),
    created_at    INTEGER NOT NULL,
    CHECK (kind <> 'monthly' OR amount > 0)
);
CREATE INDEX charges_enrollment ON charges (enrollment_id);
CREATE UNIQUE INDEX charges_monthly ON charges (enrollment_id, month) WHERE kind = 'monthly';

-- A negative amount is a refund. Payments are never deleted: the owner cancels one with a reason,
-- and a cancelled payment no longer counts.
CREATE TABLE payments (
    id            INTEGER PRIMARY KEY,
    receipt_no    INTEGER NOT NULL UNIQUE,
    student_id    INTEGER NOT NULL REFERENCES students (id),
    enrollment_id INTEGER NOT NULL REFERENCES enrollments (id),
    amount        INTEGER NOT NULL CHECK (amount <> 0),
    method        TEXT    NOT NULL CHECK (method IN ('cash', 'card', 'transfer')),
    note          TEXT    NOT NULL DEFAULT '',
    taken_by      INTEGER NOT NULL REFERENCES users (id),
    paid_at       INTEGER NOT NULL,
    -- The centre's local date of paid_at, for the day's cash.
    paid_on       TEXT    NOT NULL,
    cancelled_at  INTEGER,
    cancelled_by  INTEGER REFERENCES users (id),
    cancel_reason TEXT    NOT NULL DEFAULT ''
);
CREATE INDEX payments_enrollment ON payments (enrollment_id);
CREATE INDEX payments_student ON payments (student_id);
CREATE INDEX payments_day ON payments (paid_on);
