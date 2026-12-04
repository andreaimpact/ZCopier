---
name: Zcopier
description: A calm copy queue for Windows that you read at a glance.
colors:
  brand-mint: "#3ddc9f"
  brand-ink: "#062018"
  accent-light: "#11744e"
  accent-soft-light: "#d9f7eb"
  accent-dark: "#3ddc9f"
  accent-soft-dark: "rgba(61, 220, 159, 0.13)"
  warn-light: "#a15c00"
  warn-soft-light: "#fbecd6"
  warn-dark: "#f2b35b"
  danger-light: "#b3261e"
  danger-soft-light: "#f9dedc"
  danger-dark: "#ff6b6b"
  ok-light: "#1d7a3a"
  bg-light: "#f5f6f4"
  panel-light: "#ffffff"
  text-light: "#1c2321"
  muted-light: "#66706d"
  line-light: "#dfe3e0"
  track-light: "#e8ebe9"
  bg-dark: "#0b1012"
  panel-dark: "#11181b"
  panel-hi-dark: "#141d20"
  text-dark: "#e8eef0"
  muted-dark: "#8c999e"
  line-dark: "#1f2a2e"
  track-dark: "#1b2427"
typography:
  headline:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.3
  title:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 600
    lineHeight: 1.4
  body:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.4
  secondary:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.4
    fontFeature: "tnum"
  label:
    fontFamily: "Segoe UI Variable Text, Segoe UI, system-ui, sans-serif"
    fontSize: "11.5px"
    fontWeight: 600
    letterSpacing: "0.4px"
rounded:
  control: "7px"
  inset: "8px"
  card: "10px"
  dialog: "14px"
  pill: "99px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "20px"
components:
  button-primary:
    backgroundColor: "{colors.accent-light}"
    textColor: "{colors.panel-light}"
    rounded: "{rounded.control}"
    padding: "5px 11px"
  button-secondary:
    backgroundColor: "{colors.panel-light}"
    textColor: "{colors.text-light}"
    rounded: "{rounded.control}"
    padding: "5px 11px"
  chip-running:
    backgroundColor: "{colors.accent-soft-light}"
    textColor: "{colors.accent-light}"
    rounded: "{rounded.pill}"
    padding: "1px 8px"
  job-card:
    backgroundColor: "{colors.panel-light}"
    rounded: "{rounded.card}"
    padding: "10px 12px"
  dialog:
    backgroundColor: "{colors.panel-light}"
    rounded: "{rounded.dialog}"
    padding: "20px"
---

# Design System: Zcopier

## Overview

**Creative North Star: "The Quiet Instrument"**

Zcopier is a gauge, not a dashboard. A copy runs unattended almost all the time, so the window is built to be read in a glance from across the desk: how long is left, how fast it is going, and whether anything needs you. Everything else stays quiet until it is needed. The speed graph drawn behind the progress bar is the needle of the instrument and the product's one visual signature.

The system is a Windows desktop utility in Operate mode: system font, native controls, small radii, hairline borders, tabular numerals. Brand lives in precise details (the mint mark, the graph, honest estimates like "at least 9 s left") rather than decoration. Light and dark are the same product in two lights: same type, same shapes, same colour family.

**Key Characteristics:**
- Glanceable first: time left and percentage are the largest numbers on screen.
- One colour family: mint is the brand in both themes; its deep variant carries text and buttons in light.
- Honest states: errors are named in red at the end, never summed up as "finished".
- Quiet controls: buttons for jobs that haven't started appear on hover or focus.

## Colors

A single mint family on neutral grey-green surfaces, with amber for paused or risky and red for errors.

### Primary
- **Signal Mint** (brand-mint): the logo in both themes; the accent of the dark theme (buttons, fills, graph line); selection highlight in both.
- **Deep Mint** (accent-light): the light theme's accent for text, primary buttons, fills and the graph line. Same hue as Signal Mint, dark enough for 5.8:1 on white.
- **Mint Wash** (accent-soft-light / accent-soft-dark): running chips and the band of the speed graph.
- **Mint Ink** (brand-ink): text and marks on Signal Mint.

### Secondary
- **Amber** (warn-light / warn-dark): paused and held states, the "Move" label, notes that explain what happens to the user's files.
- **Alarm Red** (danger-light / danger-dark): errors, failed jobs, destructive actions.

### Neutral
- **Paper** (bg-light) and **Night** (bg-dark): window background.
- **Panel** (panel-light / panel-dark): cards, header, dialogs.
- **Ink** (text-light / text-dark) and **Graphite** (muted-light / muted-dark): primary and secondary text.
- **Hairline** (line-light / line-dark): borders. **Track** (track-light / track-dark): empty progress bars.

### Named Rules
**The One Family Rule.** Light and dark use the same hue for the accent. A colour that exists in only one theme is a bug.

**The Mint Is Not Text Rule.** Signal Mint never carries text on a light surface; use Deep Mint.

## Typography

**Body Font:** Segoe UI Variable Text (with Segoe UI, system-ui)

**Character:** the Windows system face, so Zcopier reads as part of the OS. Numbers use tabular figures so progress never jitters.

### Hierarchy
- **Headline** (600, 18px): app name and dialog titles.
- **Title** (600, 14px): job titles, time left on a running job, section titles in Settings.
- **Body** (400, 14px): dialog text, checkboxes, comparison tables.
- **Secondary** (400, 12.5px, tabular): stats, paths, routes, notes.
- **Label** (600, 11.5px, uppercase for the Copy/Move kind): chips, kind labels, bar labels.

### Named Rules
**The Four Sizes Rule.** Text uses 11.5, 12.5, 14 and 18px only.

**The Number Up Front Rule.** Time left is never smaller than the job title.

## Layout

A single column: header (brand, summary, toolbar), whole-queue panel, then the job list with 8px gaps and 16px side padding. Job cards are a three-column grid (drag handle, body, controls). Below 640px controls move under the body; below 700px the toolbar shows icons only so the header keeps one row. The compact view is a 440px-wide window sized to its content.

## Elevation & Depth

Flat. Depth comes from tonal layering (Paper behind Panel) and hairline borders. Only dialogs cast a shadow, and only in dark. No glows.

### Named Rules
**The No Halo Rule.** No zero-offset coloured shadows; a focus ring or a border does that job.

## Shapes

Small, even radii: controls 7px, inset lists 8px, cards 10px, dialogs 14px, chips and bars fully round. The same values in both themes.

## Components

### Buttons
- **Shape:** gently rounded (7px).
- **Primary:** Deep Mint (light) or Signal Mint (dark) fill, 600 weight. One per view.
- **Secondary:** panel fill with hairline border; border turns accent on hover.
- **Danger:** text in Alarm Red; never the default button of a dialog.
- **Icon buttons:** drawn 16px SVG icons with 1.6 stroke; never Unicode glyphs or emoji. Toolbar buttons pair an icon with a label.
- **Focus:** 2px accent outline, 1px offset.

### Chips
- **Style:** pill, 11.5px; tinted background with the state colour as text (running mint, paused amber, done green, failed red, queued neutral).

### Cards / Containers
- **Corner Style:** 10px. **Background:** Panel. **Border:** hairline. **Padding:** 10px 12px; queued jobs collapse to one line.

### Inputs / Fields
- **Style:** panel fill, hairline border, 7px radius, native checkboxes and radios tinted with the accent.

### Speed graph (signature)
The bar becomes 26px tall while it has a speed history; a canvas draws speed against bytes copied in the accent colour over Mint Wash, amber when paused. It appears on the whole queue, running jobs and the compact view.

## Do's and Don'ts

### Do:
- **Do** put time left and percentage on the title line in 14px semibold.
- **Do** explain in an amber note what an option does to the user's files (Move, conflicts, cancel).
- **Do** make the non-destructive choice the default and focused button of a dialog.
- **Do** use the same names everywhere: Replace, Replace if newer, Keep both, Skip, Ask me; Start now, Top of queue, End of queue.

### Don't:
- **Don't** add a style to only one theme (uppercase titles, bold buttons, glow).
- **Don't** use Unicode symbols or emoji as icons.
- **Don't** summarise a queue with failures as "finished".
- **Don't** add font sizes outside the four steps.
