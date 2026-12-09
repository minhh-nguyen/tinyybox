# Direction

Decided on 2026-12-09.

> **Messy Excel in, clean Excel out.**

Drop in a messy spreadsheet and get clean, linked lists in about a minute, on
your own computer, with no account.

## What makes tinyybox different

| Strength               | What the user gets                                       | Today                                                                      |
| ---------------------- | -------------------------------------------------------- | -------------------------------------------------------------------------- |
| **Cleans up files**    | names spelled several ways become one                    | import and links work; duplicates are combined by hand                     |
| **Light and portable** | a small app and one data file to carry between computers | 8.4 MB Mac program; not packaged, not tried on Windows or from a USB stick |
| **Fast**               | no waiting                                               | 100,000 rows import in about 0.3 s on an Apple M5                          |

A no-code database in one offline SQLite file is not new: Grist Desktop and
indiDatabase already do that. The combination above is our bet. We have not yet
tried those apps to confirm that they lack it.

## First version to show people

1. **Find duplicate names.** After an import, suggest records that may be the
   same and combine them with one click. The import itself still asks nothing.
2. **Export to Excel**, so the clean data can go to someone without tinyybox.

## Later

1. Totals, such as today's sales.
2. A phone app for quick entry, without sync.
3. Sync between devices. Two devices can give new records the same id, so this
   needs ids that never clash, which changes the file format.

## How to decide

- Simple first, then features, then performance. Keep SQLite.
- Leave out what makes the app heavier or adds steps for the user.
- The "one minute" is a goal. Measure it from dropping the file to clean lists.
