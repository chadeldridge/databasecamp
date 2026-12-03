-- dbc:script
-- name = "Find person"
-- description = "Look up a person by name"
-- dialect = "postgres"
-- [vars.NAME]
-- type = "text"
-- [vars.SINCE]
-- type = "date"
-- default = "2020-01-01"
SELECT first, last FROM people WHERE name = {{NAME}} AND created >= {{SINCE}};
