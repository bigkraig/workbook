-- Who may use this Workbook besides its owners (config: [access] owners). The sign-in gate says
-- who is asking (a verified email); a request is served only when that address is an owner or is
-- listed here. Removing a row takes the access away. Times are Unix seconds.
CREATE TABLE invitations (
    email       TEXT PRIMARY KEY,
    note        TEXT,
    invited_by  TEXT,
    created_at  BIGINT NOT NULL,
    accepted_at BIGINT
);
