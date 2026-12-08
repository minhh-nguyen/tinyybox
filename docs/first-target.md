# First target: a small bakery

The first goal tinyybox tries to achieve, following [the direction](direction.md).
The bakery is a test case; tinyybox remains a general tool for any small shop.

## User

A bakery owner who uses Excel and doesn't know databases.

## Problem

They type the product name for every sale, so "Croissant" and "croisant" get
counted separately.

## What they need to do

1. Drop in their sales spreadsheet.
2. Combine the names that tinyybox suggests are the same.
3. Export the clean data to Excel.

## Lists

- **Products:** name
- **Sales:** date, product (picked from Products), quantity, price at the time
  of sale

## Screens

- Import preview
- Product list, with suggested duplicates
- Sales list

## Not in the first version

- Today's total
- Phone app and sync
- Drag and drop
- Printing
- Custom reports

## It works if

The owner turns their own messy spreadsheet into a clean one in about a minute,
without help.
