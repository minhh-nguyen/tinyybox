# First target: a small bakery

The first goal tinyybox tries to achieve. The bakery is a test case; tinyybox
remains a general tool for any small shop.

## User

A bakery owner who uses Excel and doesn't know databases.

## Problem

They type the product name for every sale, so "Croissant" and "croisant" get
counted separately.

## What they need to do

1. Keep a list of products and prices.
2. Record a sale by picking a product from that list.
3. See today's total sales.

## Tables

- **Products:** name, price
- **Sales:** date, product (picked from Products), quantity, price at the time
  of sale

## Screens

- Product list
- Sales list
- Today's total

## Not in the first version

- Drag and drop
- Printing
- Custom reports

## It works if

The owner can record a sale without help.
