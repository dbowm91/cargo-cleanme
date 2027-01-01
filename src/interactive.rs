//! Interactive workspace selection for `cargo cleanme -i`.
//!
//! This module is a **selection surface**. It resolves the cleanup units the
//! engine would consider and returns chosen workspace roots. It never deletes
//! anything; cleanup uses the ordinary `cargo clean` path and final proof.
//! That is why the selection is expressed as a filter over *already proven*
//! candidates: it cannot add candidates, reclassify them, or unblock a scope.
//!
//! `Session` is a pure state machine that renders lines. [`Terminal`] owns real
//! terminal I/O, making lifecycle behavior testable with a fake. The list
//! repaints in place below the prompt and is erased on exit; it uses no
//! alternate screen. Progress output must not use raw mode or an alternate
//! screen, which can strand scrollback or make a crash unrecoverable.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

use crate::cleanup::CleanupCandidate;
use crate::report::{escape_path_text, format_bytes};

/// Which set of keys is live.
///
/// NOR is the default. INS is only reachable by asking for it (`i`), and it is
/// a text field: every printable key inserts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Normal,
    Insert,
}

impl Mode {
    /// Stable label used in the status line and asserted in tests.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "NOR",
            Self::Insert => "INS",
        }
    }
}

/// One key press, normalized away from the terminal library.
///
/// The state machine must be testable without a pty, so it consumes this
/// instead of `crossterm::event::KeyEvent`. The mapping is total: a key the
/// session has no binding for becomes [`Key::Ignored`] rather than an error,
/// because an unknown escape sequence is a normal event, not a failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Key {
    Up,
    Down,
    /// Move back one page of visible rows.
    PageUp,
    /// Move forward one page of visible rows.
    PageDown,
    /// Move to the first candidate.
    Home,
    /// Move to the last candidate.
    End,
    Char(char),
    Space,
    Backspace,
    Enter,
    Esc,
    CtrlC,
    /// No binding in the current mode.
    Ignored,
}

/// What a key press asked the session to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Keep looping.
    Continue,
    /// The operator confirmed a selection.
    ///
    /// These are canonical workspace roots in candidate order, and they become
    /// [`crate::cleanup::CleanupSelection::Roots`].
    Commit(Vec<PathBuf>),
    /// The operator quit. No cleanup runs.
    Quit,
}

/// How a selection session ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionResult {
    Selected(Vec<PathBuf>),
    Cancelled,
    /// The scope proved no cleanup unit at all, so there was nothing to
    /// choose from. A plain negative result, not a usage error: the same
    /// scope cleaned without `-i` reports zero units and exits 0, and the
    /// two spellings of one scope must agree.
    NothingToClean,
}

/// The narrow terminal seam.
///
/// Deliberately small. Everything interesting is [`Session`]; this exists only
/// so the driver loop and the raw-mode lifecycle can be exercised without a
/// real terminal.
pub trait Terminal {
    /// Take the terminal out of line-buffered/canonical mode.
    fn enter_raw(&mut self) -> io::Result<()>;
    /// Put the terminal back as `enter_raw` found it.
    ///
    /// Called on every exit path, including a panic. Must be idempotent: the
    /// RAII guard's `Drop` and an explicit restore can both reach it.
    fn restore(&mut self) -> io::Result<()>;
    /// Block until the next key press.
    fn read_key(&mut self) -> io::Result<Key>;
    /// `(columns, rows)`.
    fn size(&mut self) -> io::Result<(u16, u16)>;
    /// Move the cursor up `lines` and erase from there down.
    fn rewind(&mut self, lines: usize) -> io::Result<()>;
    /// Show or hide the terminal's own cursor.
    ///
    /// Cursor visibility is a *separate escape sequence* from the terminal
    /// mode: restoring raw mode does not restore the cursor. A session that
    /// hides the cursor owns the obligation to show it again.
    fn set_cursor_visible(&mut self, visible: bool) -> io::Result<()>;
    /// Erase the region this session painted.
    fn clear(&mut self) -> io::Result<()>;
    /// Write one frame's lines.
    ///
    /// Each line must start at column zero. In raw mode the terminal's
    /// output post-processing is off, so a bare newline is a linefeed
    /// *without* a carriage return and the next line would start where the
    /// last one ended.
    fn draw(&mut self, lines: &[String]) -> io::Result<()>;
}

/// Lines above the scrolling rows: title, status, column header, all-toggle.
const HEADER_LINES: usize = 4;

/// Lines below the scrolling rows: the key-hint bar.
const FOOTER_LINES: usize = 1;

/// Every line the frame spends on something other than a candidate row.
const CHROME_LINES: usize = HEADER_LINES + FOOTER_LINES;

/// How many candidate rows the page shows at once.
///
/// `rip` uses the same number. The point is that the frame is **bounded**: it
/// does not grow with the candidate count, so a scope with three units and a
/// scope with three hundred paint the same shape, and a long list is a list
/// you page through rather than a screenful you have to scroll.
const PAGE_ROWS: usize = 15;

/// Smallest viewport that can show one candidate row.
const MIN_LIST_ROWS: usize = 1;

/// The narrowest terminal the frame can be drawn in.
///
/// The lead — the gutter, a space, the checkbox and a space — is six cells
/// wide, so a row cannot be drawn at all below it. A terminal this narrow is
/// refused by the session gate, which is stricter; this is the layout's own
/// floor, and the one the frame's geometry is measured against.
const MIN_FRAME_WIDTH: usize = 6;

/// The narrowest terminal the surface is *useful* in.
///
/// Below this the status line cannot hold the mode, the filter field and the
/// position indicator at once, and the filter field is where the operator
/// looks. The layout still fits a narrower terminal — it degrades rather than
/// overflows — but the surface refuses to start there, because a list nobody
/// can read is not a selection.
const MIN_SESSION_WIDTH: usize = 20;

/// The shortest terminal the surface is *useful* in.
///
/// The frame's essential shape is the title, the status line, the all-toggle
/// row and one candidate row.
const MIN_SESSION_HEIGHT: usize = 6;

/// The compact form of the armed-exit hint.
///
/// A terminal too narrow for the full hint reserves this one instead, and this
/// is also the **floor** of the reserved slot at every width the surface
/// admits: the hint still has to be readable when the exit is armed, because
/// an armed exit that announces nothing is an exit the operator cannot trust.
/// Below the compact hint's width the *other* fields give way instead.
const ARMED_HINT_COMPACT: &str = "Esc again";

/// Narrowest slice of the filter kept visible when the status layout chooses
/// between the full and compact head and hint.
const MIN_FILTER_WIDTH: usize = 3;

/// Narrowest workspace-name column the layout will keep.
const MIN_NAME_WIDTH: usize = 8;

/// Width of the gutter: the cursor marker and the window edges.
const GUTTER_WIDTH: usize = 1;

/// Width of the checkbox column: `[x]` or `[ ]`.
const CHECKBOX_WIDTH: usize = 3;

/// Width of the reclaimable column.
///
/// Eleven, because `RECLAIMABLE` is eleven characters and the column header
/// has to sit over the column it names. `format_bytes` can emit eleven as
/// well (`1024.00 EiB`), so the column is exactly as wide as the widest value
/// it carries — not one character narrower, which would clip it.
const SIZE_WIDTH: usize = 11;

/// Spaces between two columns.
const COLUMN_GAP: usize = 2;

/// The hint that tells the operator a second `Esc` will exit.
///
/// Its width is reserved on the status line whether or not the exit is armed,
/// so arming the exit does not resize the filter field under the operator's
/// eyes.
const ARMED_HINT: &str = "   (Esc again to exit)";

/// Fixed furniture before the workspace name: gutter, space, checkbox, space.
const LEAD_WIDTH: usize = GUTTER_WIDTH + 1 + CHECKBOX_WIDTH + 1;

/// ANSI escapes.
///
/// The crate renders no colour anywhere else — its deterministic human report
/// is plain text because its consumers are scripts and diffs. This surface
/// owns the terminal, so it is the only place colour belongs.
const ANSI_RESET: &str = "\u{1b}[0m";
const ANSI_DIM: &str = "\u{1b}[2m";
const ANSI_BOLD: &str = "\u{1b}[1m";
const ANSI_REVERSE: &str = "\u{1b}[7m";
const ANSI_GREEN: &str = "\u{1b}[32m";
const ANSI_CYAN: &str = "\u{1b}[36m";
const ANSI_YELLOW: &str = "\u{1b}[33m";

/// The interactive selection state machine.
///
/// Pure: no IO, no clock, no terminal. Every method is a total function of
/// `self` and the key pressed.
#[derive(Clone, Debug)]
pub struct Session {
    candidates: Vec<CleanupCandidate>,
    /// Display names parallel to `candidates`.
    labels: Vec<String>,
    /// Check flags parallel to `candidates`; filtering never renumbers them.
    checked: Vec<bool>,
    /// Candidate indices surviving the current filter, in candidate order.
    visible: Vec<usize>,
    /// Row index: 0 is the all-toggle, 1..=visible.len() are candidates.
    cursor: usize,
    /// Index into `visible` of the first painted candidate row.
    scroll: usize,
    mode: Mode,
    filter: String,
    /// In NOR, `Esc` arms exit; a second `Esc` quits.
    exit_armed: bool,
    width: usize,
    height: usize,
    /// ANSI styling, chosen by the driver to keep the session pure.
    color: bool,
}

impl Session {
    /// Build a session with all candidates initially unchecked.
    ///
    /// Nothing is checked initially: "All" is one keystroke away, and
    /// pre-checking everything would make `Enter` destructive by default — a
    /// selection UI whose default is "delete all of it" is a trap wearing a
    /// checkbox.
    pub fn new(candidates: Vec<CleanupCandidate>) -> Self {
        let checked = vec![false; candidates.len()];
        let visible = (0..candidates.len()).collect();
        let labels = unique_labels(&candidates);
        Self {
            candidates,
            labels,
            checked,
            visible,
            cursor: 0,
            scroll: 0,
            mode: Mode::Normal,
            filter: String::new(),
            exit_armed: false,
            width: 80,
            height: 24,
            color: true,
        }
    }

    /// Set ANSI styling.
    pub fn with_color(mut self, color: bool) -> Self {
        self.color = color;
        self
    }

    /// Adopt the real terminal geometry.
    pub fn with_size(mut self, width: u16, height: u16) -> Self {
        self.set_size(width, height);
        self
    }

    /// Adopt current terminal geometry, preserving state and reclamping layout.
    pub fn set_size(&mut self, width: u16, height: u16) {
        // Keep width exact: a wider frame wraps and breaks row-count erasure.
        self.width = (width as usize).max(MIN_FRAME_WIDTH);
        self.height = (height as usize).max(1);
        let max = self.rows().saturating_sub(1);
        if self.cursor > max {
            self.cursor = max;
        }
        self.ensure_cursor_visible();
    }

    /// Total candidate count, unfiltered.
    pub fn candidate_count(&self) -> usize {
        self.candidates.len()
    }

    /// Visible candidates; filtering matches full paths, not display labels.
    pub fn visible_count(&self) -> usize {
        self.visible.len()
    }

    /// How many candidates are checked right now, across the whole list.
    pub fn selected_count(&self) -> usize {
        self.checked.iter().filter(|c| **c).count()
    }

    /// Reclaimable bytes across every checked candidate.
    pub fn selected_bytes(&self) -> u64 {
        self.candidates
            .iter()
            .zip(&self.checked)
            .filter(|(_, c)| **c)
            .map(|(candidate, _)| candidate.bytes)
            .sum()
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Candidate index under the cursor, or `None` on the all-toggle row.
    pub fn cursor_candidate(&self) -> Option<usize> {
        if self.cursor == 0 {
            None
        } else {
            self.visible.get(self.cursor - 1).copied()
        }
    }

    /// Whether every candidate — including those hidden by the filter — is
    /// checked.
    fn all_checked(&self) -> bool {
        !self.checked.is_empty() && self.checked.iter().all(|c| *c)
    }

    /// Total selectable rows, including the all-toggle.
    fn rows(&self) -> usize {
        self.visible.len() + 1
    }

    /// Candidate rows per page, bounded by both `PAGE_ROWS` and terminal height.
    ///
    ///
    fn list_rows(&self) -> usize {
        let available = self.plan().list;
        let wanted = self.visible.len().max(MIN_LIST_ROWS);
        PAGE_ROWS.min(wanted).min(available)
    }

    /// The frame's shape for the current geometry.
    fn plan(&self) -> Plan {
        Plan::for_size(self.height)
    }

    /// Apply a key; `Esc` leaves INS but preserves the filter.
    pub fn on_key(&mut self, key: Key) -> Outcome {
        // Ctrl-C is the only key that quits from inside INS: `q` there is a
        // letter in a text field, not a command.
        if key == Key::CtrlC {
            return Outcome::Quit;
        }
        match self.mode {
            Mode::Normal => self.on_key_normal(key),
            Mode::Insert => self.on_key_insert(key),
        }
    }

    fn on_key_normal(&mut self, key: Key) -> Outcome {
        match key {
            Key::Up => self.move_cursor(-1),
            Key::Down | Key::Char('j') => self.move_cursor(1),
            Key::PageUp => self.move_page(-1),
            Key::PageDown => self.move_page(1),
            Key::Home => self.move_to_start(),
            Key::End => self.move_to_end(),
            Key::Char('k') => self.move_cursor(-1),
            Key::Space => self.toggle_cursor_row(),
            Key::Char('i') => {
                self.mode = Mode::Insert;
                // Re-arm on entering INS: a half-finished exit must not be
                // carried into a later, deliberate quit.
                self.exit_armed = false;
            }
            Key::Esc => {
                if self.exit_armed {
                    return Outcome::Quit;
                }
                self.exit_armed = true;
            }
            Key::Enter => return self.commit(),
            Key::Char('q') => return Outcome::Quit,
            Key::Char(_) | Key::Backspace | Key::Ignored => {}
            // Already handled in `on_key`; repeated here so the function is
            // total on its own. A TUI must never reach a panic path.
            Key::CtrlC => return Outcome::Quit,
        }
        Outcome::Continue
    }

    fn on_key_insert(&mut self, key: Key) -> Outcome {
        match key {
            // Esc returns to NOR keeping the filter.
            Key::Esc => self.mode = Mode::Normal,
            Key::Enter => return self.commit(),
            Key::Backspace => {
                self.filter.pop();
                self.refilter();
            }
            Key::Space => {
                // Space is a filter character. `normalize` maps `Char(' ')`
                // onto `Key::Space` in every mode, so treating it as a no-op
                // here would make any workspace path containing a space
                // impossible to filter for.
                self.filter.push(' ');
                self.refilter();
            }
            Key::Char(c) => {
                self.filter.push(c);
                self.refilter();
            }
            // Arrows and paging are NOR commands; INS is a one-line field, so
            // there is no sensible in-field meaning for them.
            Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End => {}
            Key::Ignored => {}
            // Already handled in `on_key`; repeated here so the function is
            // total on its own.
            Key::CtrlC => return Outcome::Quit,
        }
        Outcome::Continue
    }

    fn move_cursor(&mut self, delta: isize) {
        let max = self.rows().saturating_sub(1) as isize;
        let next = (self.cursor as isize + delta).clamp(0, max);
        self.set_cursor(next as usize);
    }

    /// Move by one page of visible rows.
    fn move_page(&mut self, direction: isize) {
        let page = self.list_rows() as isize;
        self.move_cursor(direction * page);
    }

    /// `Home` selects the first candidate; the all-toggle remains one `Up` away.
    fn move_to_start(&mut self) {
        let target = if self.visible.is_empty() { 0 } else { 1 };
        self.set_cursor(target);
    }

    /// Move the cursor to the last candidate.
    fn move_to_end(&mut self) {
        self.set_cursor(self.visible.len());
    }

    /// Park the cursor on a row and cancel any pending exit.
    fn set_cursor(&mut self, target: usize) {
        let max = self.rows().saturating_sub(1);
        self.cursor = target.min(max);
        // Any navigation cancels a pending exit: arming is a deliberate
        // two-step, not a state that follows the operator around.
        self.exit_armed = false;
        self.ensure_cursor_visible();
    }

    /// Toggle the row under the cursor.
    ///
    /// The all-toggle applies to the **whole** list, filtered or not: a toggle
    /// that secretly obeyed the filter would make "all" mean "whatever happens
    /// to be on screen". The row states its own arithmetic (`N/M selected`), so
    /// the scope is never in doubt.
    fn toggle_cursor_row(&mut self) {
        if self.cursor == 0 {
            let target = !self.all_checked();
            self.checked.fill(target);
        } else if let Some(idx) = self.cursor_candidate() {
            self.checked[idx] = !self.checked[idx];
        }
        self.exit_armed = false;
    }

    /// Rebuild filtered candidates and reset the cursor to the all-toggle.
    /// Rebuild the visible set from the filter, then park the cursor.
    fn refilter(&mut self) {
        let needle = self.filter.to_lowercase();
        self.visible = if needle.is_empty() {
            (0..self.candidates.len()).collect()
        } else {
            (0..self.candidates.len())
                .filter(|&i| {
                    self.candidates[i]
                        .root
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&needle)
                })
                .collect()
        };
        self.cursor = 0;
        self.scroll = 0;
    }

    /// Scroll minimally to show the cursor; row 0 is fixed in the chrome.
    /// Park the cursor on a row and cancel any pending exit.
    fn ensure_cursor_visible(&mut self) {
        let page = self.list_rows();
        if self.cursor == 0 {
            self.scroll = 0;
            return;
        }
        if self.scroll > self.cursor - 1 {
            self.scroll = self.cursor - 1;
        }
        // Guarded: this branch requires `cursor - 1 >= page`, so the
        // subtraction cannot underflow.
        if self.scroll + page < self.cursor {
            self.scroll = self.cursor - page;
        }
        let max_scroll = self.visible.len().saturating_sub(page);
        if self.scroll > max_scroll {
            self.scroll = max_scroll;
        }
    }

    /// Commit checked roots; an empty selection continues instead of closing.
    fn commit(&mut self) -> Outcome {
        let roots: Vec<PathBuf> = self
            .candidates
            .iter()
            .zip(&self.checked)
            .filter(|(_, c)| **c)
            .map(|(candidate, _)| candidate.root.clone())
            .collect();
        if roots.is_empty() {
            return Outcome::Continue;
        }
        Outcome::Commit(roots)
    }

    /// Render one frame as terminal lines, without terminal I/O.
    pub fn frame(&self) -> Vec<String> {
        let width = self.width;
        let plan = self.plan();
        let page = self.list_rows();
        let columns = self.columns();
        let mut out = Vec::with_capacity(CHROME_LINES + page);

        if plan.title {
            out.push(self.title_line(width));
        }
        if plan.status {
            out.push(self.status_line(width));
        }
        if plan.all {
            out.push(self.all_row(width));
        }
        if plan.header {
            out.push(self.column_header(&columns, width));
        }

        if page > 0 {
            if self.visible.is_empty() {
                // The row is truncated like every other line in the frame: a
                // line wider than the terminal wraps onto a second physical
                // row, and the frame then occupies one row more than its line
                // count — so the erase starts one row too low and leaves the
                // title standing above the prompt.
                out.push(pad(
                    &truncate_end("    (no workspace matches the filter)", width),
                    width,
                ));
                for _ in 1..page {
                    out.push(String::new());
                }
            } else {
                let end = (self.scroll + page).min(self.visible.len());
                for idx in self.scroll..end {
                    out.push(self.candidate_row(idx, end, &columns, width));
                }
                for _ in end..(self.scroll + page) {
                    out.push(String::new());
                }
            }
        }

        if plan.hint {
            out.push(self.hint_bar(width));
        }
        debug_assert!(out.len() <= self.height.saturating_sub(1).max(1));
        out
    }

    /// The title line: what the surface is, and the selection arithmetic.
    fn title_line(&self, width: usize) -> String {
        let selected = self.selected_count();
        let total = self.candidates.len();
        let head = "cargo-cleanme — select workspaces — ";
        let body = format!(
            "{selected} selected of {total}, {} reclaimable",
            format_bytes(self.selected_bytes()).trim()
        );
        let truncated = truncate(&format!("{head}{body}"), width);
        if !self.color {
            return pad(&truncated, width);
        }
        // Keep the arithmetic emphasized when truncation removes the title.
        let body_cells = display_width(&body);
        let truncated_cells = display_width(&truncated);
        let styled = if truncated_cells >= body_cells {
            let chrome: String = truncated
                .chars()
                .take(truncated_cells - body_cells)
                .collect();
            format!("{ANSI_DIM}{chrome}{ANSI_RESET}{ANSI_BOLD}{body}{ANSI_RESET}")
        } else {
            // The arithmetic itself was cut: there is nothing to single out.
            format!("{ANSI_DIM}{truncated}{ANSI_RESET}")
        };
        pad_visible(&styled, width)
    }

    /// Mode/filter line; reserve the armed-exit slot so the filter never shifts.
    ///
    /// The right-hand side carries two right-anchored fields — the armed-exit
    /// hint and the position indicator — and the left-hand side carries the
    /// mode and the filter. The hint's slot is reserved whether or not the exit
    /// is armed, so arming it never resizes the filter field under the
    /// operator's eyes. The full head and the full hint are used only when the
    /// remaining budget can still show part of the filter; a narrower line uses
    /// the compact head and hint instead of hiding the field outright. When
    /// the position indicator itself would crowd the filter out of an admitted
    /// terminal, it gives way first — to its compact form, then to truncation —
    /// so the filter stays readable.
    fn status_line(&self, width: usize) -> String {
        let mode = self.mode.as_str();
        let caret = if self.mode == Mode::Insert { "_" } else { "" };
        let filter = if self.filter.is_empty() && self.mode == Mode::Normal {
            "<none>".to_string()
        } else {
            self.filter.clone()
        };
        let full_head = format!("{mode}  filter: ");
        let compact_head = format!("{mode} ");
        let full_position = self.position_indicator();
        let compact_position = self.position_indicator_compact();
        let full_slot = display_width(ARMED_HINT);
        let compact_slot = display_width(ARMED_HINT_COMPACT);
        let full_head_width = display_width(&full_head);
        let compact_head_width = display_width(&compact_head);
        let caret_width = display_width(caret);
        // The one-cell gap keeps the left field separated from the position.
        let gap = 1;
        let filter_need = if filter.is_empty() {
            0
        } else {
            MIN_FILTER_WIDTH.min(display_width(&filter))
        };
        let fits = |slot: usize, head_width: usize, position: &str| {
            slot + gap + caret_width + head_width + filter_need + display_width(position) <= width
        };
        let (slot, head, position) = if width < MIN_SESSION_WIDTH {
            // Below the admitted minimum keep the frame-fitting fallback: the
            // hint is kept readable where it fits, and the other fields give
            // way to the terminal.
            let full_head_need = full_head_width + MIN_FILTER_WIDTH;
            let compact_head_need = compact_head_width + MIN_FILTER_WIDTH;
            let left_for = |slot: usize| {
                width.saturating_sub(slot + display_width(&full_position) + caret_width + gap)
            };
            let slot = if left_for(full_slot) >= full_head_need {
                full_slot
            } else if left_for(compact_slot) >= compact_head_need
                || width >= compact_slot + display_width(&full_position)
            {
                // The compact slot when it leaves room for the head and a filter
                // minimum, or at least keeps the hint and position on the line.
                compact_slot
            } else {
                0
            };
            let left_budget = left_for(slot);
            let head = if left_budget >= full_head_need {
                full_head.clone()
            } else {
                compact_head.clone()
            };
            (slot, head, full_position.clone())
        } else if fits(full_slot, full_head_width, &full_position) {
            (full_slot, full_head.clone(), full_position.clone())
        } else if fits(compact_slot, full_head_width, &full_position) {
            (compact_slot, full_head.clone(), full_position.clone())
        } else if fits(compact_slot, compact_head_width, &full_position) {
            (compact_slot, compact_head.clone(), full_position.clone())
        } else if fits(compact_slot, compact_head_width, &compact_position) {
            (compact_slot, compact_head.clone(), compact_position)
        } else {
            // Even the compact position is too wide: keep the compact slot and
            // head, the filter minimum, the caret and the gap, and cut the
            // position down to what is left.
            let position_budget = width.saturating_sub(
                compact_slot + gap + caret_width + compact_head_width + filter_need,
            );
            (
                compact_slot,
                compact_head.clone(),
                truncate_end(&compact_position, position_budget),
            )
        };
        let left_budget = width.saturating_sub(slot + display_width(&position) + caret_width + gap);
        let head = truncate_end(&head, left_budget);
        let room = left_budget.saturating_sub(display_width(&head));
        let left = format!("{head}{}{caret}", truncate_end(&filter, room));
        let armed = self.mode == Mode::Normal && self.exit_armed;
        let armed_text = if !armed {
            ""
        } else if slot >= full_slot {
            ARMED_HINT
        } else if slot >= compact_slot {
            ARMED_HINT_COMPACT
        } else {
            ""
        };
        let right = format!("{armed_text:<slot$}{position}", slot = slot);
        let gap = width.saturating_sub(display_width(&left) + display_width(&right));
        format!("{left}{}{right}", " ".repeat(gap))
    }

    /// Where the cursor is in the filtered list.
    ///
    /// The all-toggle is not a candidate, so it has no position in it.
    fn position_indicator(&self) -> String {
        let total = self.visible.len();
        if self.cursor == 0 {
            format!("—/{total}")
        } else {
            format!("{}/{total}", self.cursor)
        }
    }

    /// The position indicator without the list size, for narrow lines.
    ///
    /// The list total is the first thing to give way when the full indicator
    /// would leave no room for the filter; the cursor row is still shown.
    fn position_indicator_compact(&self) -> String {
        if self.cursor == 0 {
            "—".to_string()
        } else {
            self.cursor.to_string()
        }
    }

    /// The column header line.
    ///
    /// It names the columns, so the numbers have something to be numbers of.
    fn column_header(&self, columns: &Columns, width: usize) -> String {
        let mut plain = String::new();
        plain.push_str(&" ".repeat(LEAD_WIDTH));
        plain.push_str(&pad(&truncate("WORKSPACE", columns.name), columns.name));
        if columns.size {
            plain.push_str(&" ".repeat(COLUMN_GAP));
            plain.push_str(&pad_left("RECLAIMABLE", SIZE_WIDTH));
        }
        if columns.own > 0 {
            plain.push_str(&" ".repeat(columns.own_gap));
            plain.push_str(&pad(&truncate_end("OWNERSHIP", columns.own), columns.own));
        }
        if !self.color {
            return pad(&plain, width);
        }
        format!("{ANSI_DIM}{}{ANSI_RESET}", pad_visible(&plain, width))
    }

    /// The all-toggle row.
    ///
    /// It states its own arithmetic, right-aligned at the frame's edge, so
    /// "all" is never a guess about what it would take.
    fn all_row(&self, width: usize) -> String {
        let selected = self.selected_count();
        let total = self.candidates.len();
        let mark = if self.all_checked() {
            "x"
        } else if selected > 0 {
            "-"
        } else {
            " "
        };
        let pointer = if self.cursor == 0 { '>' } else { ' ' };
        let label = format!("[{mark}] all");
        let arithmetic = format!("({selected}/{total} selected)");
        // The row is truncated rather than wrapped: a line wider than the
        // frame is the one thing the frame must never do.
        let left = truncate_end(&format!("{pointer} {label}"), width);
        // The row's own restatement of the count is the first thing to go: the
        // title line carries the same arithmetic, and a row wider than the
        // frame would wrap it.
        let arithmetic = if display_width(&left) + display_width(&arithmetic) <= width {
            arithmetic
        } else {
            String::new()
        };
        let gap = width.saturating_sub(display_width(&left) + display_width(&arithmetic));
        let plain = format!("{left}{}{arithmetic}", " ".repeat(gap));
        if self.cursor == 0 && self.color {
            return format!("{ANSI_REVERSE}{plain}{ANSI_RESET}");
        }
        if !self.color {
            return plain;
        }
        let mark_style = if self.all_checked() { ANSI_GREEN } else { "" };
        // The coloured row is built from the same truncated pieces as the
        // plain one. Rebuilding it from the raw label made it two cells wider
        // than the frame on a narrow terminal, and a wrapped row leaves
        // residue above the prompt when the frame is erased.
        let styled_label = truncate_end(&label, width.saturating_sub(2));
        let mut styled = String::new();
        styled.push(pointer);
        styled.push(' ');
        styled.push_str(&self.paint(mark_style, &styled_label));
        styled.push_str(&" ".repeat(gap));
        if !arithmetic.is_empty() {
            styled.push_str(&self.paint(ANSI_DIM, &arithmetic));
        }
        styled
    }

    /// One candidate row.
    fn candidate_row(&self, idx: usize, end: usize, columns: &Columns, width: usize) -> String {
        let candidate_idx = self.visible[idx];
        let candidate = &self.candidates[candidate_idx];
        let checked = self.checked[candidate_idx];
        let mark = if checked { "x" } else { " " };
        let checkbox = format!("[{mark}]");
        let label = &self.labels[candidate_idx];
        let size = format_bytes(candidate.bytes).trim().to_string();
        let ownership = ownership_cell(candidate, columns);
        let gutter = self.gutter_char(idx, end);

        let mut plain = String::new();
        plain.push(gutter);
        plain.push(' ');
        plain.push_str(&checkbox);
        plain.push(' ');
        plain.push_str(&pad(&truncate(label, columns.name), columns.name));
        if columns.size {
            plain.push_str(&" ".repeat(COLUMN_GAP));
            plain.push_str(&pad_left(&truncate(&size, SIZE_WIDTH), SIZE_WIDTH));
        }
        if columns.own > 0 {
            plain.push_str(&" ".repeat(columns.own_gap));
            // The head of the annotation is the class — `private`, `shared`,
            // `external-unproven` — so the column is truncated from the right
            // and the class survives it. A row that overflowed the frame
            // wrapped it, which is the one thing the frame must never do.
            plain.push_str(&pad(&ownership, columns.own));
        }

        if self.cursor == idx + 1 {
            // The cursor's row is one solid bar, so the eye finds it in a long
            // list without reading any of it.
            let plain = pad(&plain, width);
            if self.color {
                return format!("{ANSI_REVERSE}{plain}{ANSI_RESET}");
            }
            return plain;
        }

        if !self.color {
            return pad(&plain, width);
        }

        let mut styled = String::new();
        styled.push(gutter);
        styled.push(' ');
        styled.push_str(&self.paint(if checked { ANSI_GREEN } else { "" }, &checkbox));
        styled.push(' ');
        styled.push_str(&pad(&truncate(label, columns.name), columns.name));
        if columns.size {
            styled.push_str(&" ".repeat(COLUMN_GAP));
            styled.push_str(&self.paint(
                ANSI_CYAN,
                &pad_left(&truncate(&size, SIZE_WIDTH), SIZE_WIDTH),
            ));
        }
        if columns.own > 0 {
            styled.push_str(&" ".repeat(columns.own_gap));
            let style = if candidate.provably_private() {
                ANSI_DIM
            } else {
                ANSI_YELLOW
            };
            styled.push_str(&self.paint(style, &pad(&ownership, columns.own)));
        }
        pad_visible(&styled, width)
    }

    /// The gutter marker for a row.
    ///
    /// `>` is the cursor. `^` and `v` mark the edges of the window when there
    /// are rows above or below it: without them a long list gives no sign that
    /// it is longer than the page.
    fn gutter_char(&self, idx: usize, end: usize) -> char {
        if self.cursor == idx + 1 {
            return '>';
        }
        if idx == self.scroll && self.scroll > 0 {
            return '^';
        }
        if idx + 1 == end && end < self.visible.len() {
            return 'v';
        }
        ' '
    }

    /// The key-hint bar.
    ///
    /// A surface that has keys the operator has to remember is a surface that
    /// teaches them by refusing.
    fn hint_bar(&self, width: usize) -> String {
        let full = "[↑↓/PgUp/PgDn move • Space select • i filter • Enter clean • Esc quit]";
        let compact = "[↑↓ PgUp/PgDn • Space • i • Enter • Esc]";
        let hints = if display_width(full) <= width {
            full
        } else {
            compact
        };
        let plain = pad(&truncate_end(hints, width), width);
        if !self.color {
            return plain;
        }
        format!("{ANSI_DIM}{plain}{ANSI_RESET}")
    }

    /// Wrap `text` in an ANSI style, or leave it alone when colour is off.
    fn paint(&self, style: &str, text: &str) -> String {
        if !self.color || style.is_empty() {
            return text.to_string();
        }
        format!("{style}{text}{ANSI_RESET}")
    }

    /// Work out the column widths for the current geometry and candidate set.
    ///
    /// Size is right-aligned; ownership is omitted for uniformly private sets.
    fn columns(&self) -> Columns {
        let present = self.ownership_is_present();
        let size_fits = self.width >= LEAD_WIDTH + COLUMN_GAP + SIZE_WIDTH + MIN_NAME_WIDTH;
        // Drop size first to preserve ownership marking and prevent overflow.
        let mut size = size_fits;
        let mut columns = self.columns_with(size, present);
        if present && columns.own == 0 && size {
            // Size yields to the ownership safety signal.
            size = false;
            columns = self.columns_with(size, present);
        }
        columns
    }

    /// The column widths for one reclaimable-column choice.
    fn columns_with(&self, size: bool, present: bool) -> Columns {
        let size_gap = if size { COLUMN_GAP } else { 0 };
        // What is left after the lead and the reclaimable column is the name's
        // and the ownership column's to share.
        let available = self
            .width
            .saturating_sub(LEAD_WIDTH + size_gap + if size { SIZE_WIDTH } else { 0 });
        if !present {
            return Columns {
                name: available,
                own: 0,
                own_full: false,
                size,
                own_gap: 0,
            };
        }
        let full = self
            .candidates
            .iter()
            .map(|c| display_width(&ownership_text(c, true)))
            .max()
            .unwrap_or(0);
        if available.saturating_sub(COLUMN_GAP + full) >= MIN_NAME_WIDTH {
            return Columns {
                name: available - COLUMN_GAP - full,
                own: full,
                own_full: true,
                size,
                own_gap: COLUMN_GAP,
            };
        }
        // Fall back to the shorter class label.
        let class = self
            .candidates
            .iter()
            .map(|c| display_width(c.ownership.label()))
            .max()
            .unwrap_or(0);
        let own = class.min(available.saturating_sub(COLUMN_GAP + MIN_NAME_WIDTH));
        // Preserve at least the ownership initial before the display name.
        let own = if own == 0 && !size && available >= 1 {
            1
        } else {
            own
        };
        // A gap needs both columns to have space.
        let own_gap = if own > 0 && available > own + COLUMN_GAP {
            COLUMN_GAP
        } else {
            0
        };
        let name = if own > 0 {
            available - own - own_gap
        } else {
            available
        };
        Columns {
            name,
            own,
            own_full: false,
            size,
            own_gap,
        }
    }

    /// Whether the ownership column has anything to say.
    ///
    /// It does whenever the candidate set is not uniformly private.
    fn ownership_is_present(&self) -> bool {
        !self.candidates.is_empty() && !self.candidates.iter().all(|c| c.provably_private())
    }
}

/// Frame plan fits both axes; occupied rows are line count plus the trailing
/// newline's cursor advance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Plan {
    /// Whether the title line is drawn.
    title: bool,
    /// Whether the status line is drawn.
    status: bool,
    /// Whether the all-toggle row is drawn.
    all: bool,
    /// Whether the column header is drawn.
    header: bool,
    /// Whether the key-hint bar is drawn.
    hint: bool,
    /// How many candidate rows the page holds.
    list: usize,
}

impl Plan {
    /// Plan for terminal height; drop hint, header, then list rows as needed.
    fn for_size(height: usize) -> Self {
        // Leave one terminal row for the trailing newline.
        let budget = height.saturating_sub(1);
        const ESSENTIAL: usize = 3;
        let mut plan = Plan {
            title: true,
            status: true,
            all: true,
            header: true,
            hint: true,
            list: 0,
        };
        let mut list = budget.saturating_sub(ESSENTIAL + 2);
        if list < MIN_LIST_ROWS {
            plan.hint = false;
            list = budget.saturating_sub(ESSENTIAL + 1);
        }
        if list < MIN_LIST_ROWS {
            plan.header = false;
            list = budget.saturating_sub(ESSENTIAL);
        }
        if list < MIN_LIST_ROWS {
            // Without room for one candidate, omit the all-toggle too.
            plan.all = false;
            list = 0;
        }
        if budget < 2 {
            plan.status = false;
        }
        if budget < 1 {
            plan.title = false;
        }
        plan.list = list;
        plan
    }
}

/// The frame's column widths for the current geometry and candidate set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Columns {
    /// Width of the workspace-name column.
    name: usize,
    /// Width of the ownership column. Zero when the column is omitted.
    own: usize,
    /// Whether the ownership column carries the full wording or just the class.
    own_full: bool,
    /// Whether the reclaimable column is drawn at all.
    size: bool,
    /// The gap between the name and the ownership column.
    ///
    /// Zero when there is no name to separate it from: a gap needs a column
    /// on both sides of it.
    own_gap: usize,
}

/// The ownership annotation for one candidate.
///
/// `uncertain` is inventory-only and says so. `shared` and `external-unproven`
/// are cleanable when idle, so they keep the class label.
fn ownership_text(candidate: &CleanupCandidate, full: bool) -> String {
    if full {
        match candidate.ownership {
            crate::domain::OutputOwnershipClass::PrivateBounded => "private".to_string(),
            crate::domain::OutputOwnershipClass::Uncertain => {
                "uncertain — inventory only".to_string()
            }
            other => other.label().to_string(),
        }
    } else {
        candidate.ownership.label().to_string()
    }
}

///
/// The class label is the shortest honest description of a candidate's
/// ownership, and the full wording is used when the column is wide enough.
/// A one-cell column cannot carry either: truncating them yields an ellipsis,
/// and an ellipsis marks nothing. The class's first letter does mark it — `p`
/// for a private unit, `s` for a shared one — so a row that is not marked
/// never looks like a row that is.
fn ownership_cell(candidate: &CleanupCandidate, columns: &Columns) -> String {
    if columns.own == 1 {
        let mut out = String::new();
        out.push(candidate.ownership.label().chars().next().unwrap_or('?'));
        return out;
    }
    truncate_end(&ownership_text(candidate, columns.own_full), columns.own)
}

/// Unique escaped path suffixes name rows; collisions expand toward the full
/// path. Filtering remains against the full path.
fn unique_labels(candidates: &[CleanupCandidate]) -> Vec<String> {
    let tails: Vec<Vec<&OsStr>> = candidates
        .iter()
        .map(|c| c.root.components().map(|c| c.as_os_str()).collect())
        .collect();
    (0..candidates.len())
        .map(|i| {
            let mine = &tails[i];
            for k in 1..=mine.len() {
                let suffix = &mine[mine.len() - k..];
                let clashes = tails.iter().enumerate().any(|(j, other)| {
                    j != i
                        && other.len() >= suffix.len()
                        && other[other.len() - suffix.len()..] == *suffix
                });
                if !clashes {
                    return escape_path_text(&join_components(suffix)).into_owned();
                }
            }
            // No suffix is unique — two candidates share a path. Show the whole
            // of it rather than a name that says nothing.
            escape_path_text(&candidates[i].root.display().to_string()).into_owned()
        })
        .collect()
}

/// Join path components back into a path, using the platform separator.
///
/// The result is **not** escaped: the caller renders it, and escaping belongs
/// to the surface that renders it, not to the path arithmetic.
fn join_components(components: &[&OsStr]) -> String {
    let mut out = PathBuf::new();
    for component in components {
        out.push(component);
    }
    out.display().to_string()
}

/// Width of one character in terminal cells; wide, fullwidth, and emoji ranges
/// count as two, combining marks as zero.
fn char_width(c: char) -> usize {
    let cp = c as u32;
    // Escaped paths exclude controls; count them as zero defensively.
    if cp < 0x20 || (0x7f..0xa0).contains(&cp) {
        return 0;
    }
    // Zero-width: combining marks, the joiner, and the variation selectors.
    if (0x0300..=0x036f).contains(&cp)
        || (0x200b..=0x200f).contains(&cp)
        || (0xfe00..=0xfe0f).contains(&cp)
        || (0xfe20..=0xfe2f).contains(&cp)
        || cp == 0xfeff
    {
        return 0;
    }
    let wide = matches!(cp,
        0x1100..=0x115f            // Hangul Jamo
        | 0x16fe0..=0x16fe4        // ideographic symbols
        | 0x17000..=0x18dff        // Tangut, Khitan, Nushu
        | 0x231a..=0x231b        // watch, hourglass
        | 0x23e9..=0x23ec        // fast-forward/rewind, play/pause
        | 0x23f0                  // alarm clock
        | 0x23f3                  // hourglass flowing
        | 0x25fd..=0x25fe        // medium squares
        | 0x2614..=0x2615        // umbrella, hot beverage
        | 0x2648..=0x2653        // zodiac
        | 0x267f                  // wheelchair
        | 0x2693                  // anchor
        | 0x26a1                  // high voltage
        | 0x26aa..=0x26ab        // circles
        | 0x26bd..=0x26be        // soccer, baseball
        | 0x26c4..=0x26c5        // snowman, sun behind cloud
        | 0x26ce                  // ophiuchus
        | 0x26d4                  // no entry
        | 0x26ea                  // church
        | 0x26f2..=0x26f3        // fountain, golf
        | 0x26f5                  // sailboat
        | 0x26fa                  // tent
        | 0x26fd                  // fuel pump
        | 0x2705                  // white heavy check mark
        | 0x270a..=0x270b        // raised fist, raised hand
        | 0x2728                  // sparkles
        | 0x274c                  // cross mark
        | 0x274e                  // cross mark button
        | 0x2753..=0x2755        // question/exclamation marks
        | 0x2757                  // exclamation mark
        | 0x2795..=0x2797        // plus, minus, divide
        | 0x27b0                  // curly loop
        | 0x27bf                  // double curly loop
        | 0x2b1b..=0x2b1c        // large squares
        | 0x2b50                  // white medium star
        | 0x2b55                  // heavy large circle
        | 0x2e80..=0x303e          // CJK radicals, Kangxi, CJK symbols
        | 0x3041..=0x33ff          // Hiragana .. CJK compatibility
        | 0x3400..=0x4dbf          // CJK extension A
        | 0x4e00..=0x9fff          // CJK unified ideographs
        | 0xa000..=0xa4cf          // Yi
        | 0xa960..=0xa97f          // Hangul Jamo extended-A
        | 0xac00..=0xd7a3          // Hangul syllables
        | 0xf900..=0xfaff          // CJK compatibility ideographs
        | 0xfe10..=0xfe19          // vertical forms
        | 0xfe30..=0xfe6f          // CJK compatibility forms
        | 0xff00..=0xff60          // fullwidth forms
        | 0xffe0..=0xffe6          // fullwidth signs
        | 0x1b000..=0x1b2ff        // Kana supplement and extended
        | 0x1f000..=0x1f2ff        // mahjong, dominoes, regional indicators
        | 0x1f300..=0x1f64f        // emoji: symbols and pictographs
        | 0x1f680..=0x1f6ff        // emoji: transport
        | 0x1f900..=0x1f9ff        // emoji: supplemental symbols
        | 0x1fa70..=0x1faff        // emoji: symbols and pictographs extended-A
        | 0x20000..=0x3fffd        // CJK extensions B and beyond
    );
    if wide { 2 } else { 1 }
}

fn display_width(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// Truncate from the *left*: the tail of a path is the part that distinguishes
/// one project from another.
fn truncate(text: &str, width: usize) -> String {
    if display_width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    // The ellipsis takes the first cell; the tail is kept for as many cells as
    // are left over.
    let target = width - 1;
    let chars: Vec<char> = text.chars().collect();
    let mut start = chars.len();
    let mut used = 0usize;
    while start > 0 {
        let w = char_width(chars[start - 1]);
        if used + w > target {
            break;
        }
        used += w;
        start -= 1;
    }
    let mut out = String::from("…");
    out.extend(&chars[start..]);
    out
}

/// Truncate from the *right*: the head of a filter query is the part the
/// operator typed first and is most likely to recognise.
fn truncate_end(text: &str, width: usize) -> String {
    if display_width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let target = width - 1;
    let mut out = String::new();
    let mut used = 0usize;
    for c in text.chars() {
        let w = char_width(c);
        if used + w > target {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

fn pad(text: &str, width: usize) -> String {
    let len = display_width(text);
    if len >= width {
        return text.to_string();
    }
    let mut out = text.to_string();
    out.extend(std::iter::repeat_n(' ', width - len));
    out
}

fn pad_left(text: &str, width: usize) -> String {
    let len = display_width(text);
    if len >= width {
        return text.to_string();
    }
    let mut out = String::new();
    out.extend(std::iter::repeat_n(' ', width - len));
    out.push_str(text);
    out
}

/// The width of a line in terminal columns, ignoring ANSI escape sequences.
fn visible_width(text: &str) -> usize {
    let mut width = 0usize;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // Skip the CSI sequence up to its final byte.
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        width += char_width(c);
    }
    width
}

fn pad_visible(text: &str, width: usize) -> String {
    let visible = visible_width(text);
    if visible >= width {
        return text.to_string();
    }
    let mut out = text.to_string();
    out.extend(std::iter::repeat_n(' ', width - visible));
    out
}

/// Restores raw mode and cursor visibility on every exit, including panic;
/// they are independent obligations, so restoring raw mode does not show a
/// hidden cursor. The scope guard covers returns and `?`, and its mutable borrow
/// prevents terminal reuse until restoration.
struct TerminalGuard<'a> {
    terminal: &'a mut dyn Terminal,
    restored: bool,
}

impl TerminalGuard<'_> {
    fn restore(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        // Mark first: a failed restore must not be retried by `Drop`.
        self.restored = true;
        let mode = self.terminal.restore();
        // Try cursor restoration even if raw-mode restoration failed.
        let cursor = self.terminal.set_cursor_visible(true);
        mode.and(cursor)
    }
}

impl Drop for TerminalGuard<'_> {
    fn drop(&mut self) {
        // During unwind, do not replace the original panic with a restore error.
        let _ = self.restore();
    }
}

/// The size of the terminal the surface paints on.
///
/// The frame's geometry comes from the same query the driver uses, so the
/// precondition and the frame cannot disagree about how big the terminal is.
pub fn terminal_geometry() -> std::io::Result<(u16, u16)> {
    crossterm::terminal::size()
}

/// Refuse geometry too small for a readable status line and candidate row;
/// narrower layouts drop optional columns and chrome rather than overflow.
pub fn ensure_interactive_geometry(width: u16, height: u16) -> Result<(), String> {
    if (width as usize) < MIN_SESSION_WIDTH || (height as usize) < MIN_SESSION_HEIGHT {
        return Err(format!(
            "a terminal of {width}x{height} is too small for the interactive list; \
             it needs at least {MIN_SESSION_WIDTH}x{MIN_SESSION_HEIGHT}"
        ));
    }
    Ok(())
}

/// Require stdin and stdout to be terminals before raw mode; plain flags keep
/// this precondition testable without a real terminal.
pub fn ensure_interactive_terminal(
    stdin_is_tty: bool,
    stdout_is_tty: bool,
) -> Result<(), &'static str> {
    if !stdin_is_tty {
        return Err("standard input is not a terminal");
    }
    if !stdout_is_tty {
        return Err("standard output is not a terminal");
    }
    Ok(())
}

/// Enable ANSI unless `NO_COLOR` is set or `TERM` is `dumb`; keep `Session` pure.
fn color_enabled() -> bool {
    color_enabled_with(std::env::var_os("NO_COLOR"), std::env::var("TERM").ok())
}

/// Testable color decision with environment values passed in.
fn color_enabled_with(no_color: Option<std::ffi::OsString>, term: Option<String>) -> bool {
    if no_color.is_some() {
        return false;
    }
    !matches!(term.as_deref(), Some("dumb"))
}

/// Run a session; the raw-mode guard restores the terminal on return, error,
/// or panic.
/// runs [`Terminal::restore`].
pub fn drive(
    terminal: &mut dyn Terminal,
    candidates: Vec<CleanupCandidate>,
) -> io::Result<SessionResult> {
    let mut session = Session::new(candidates).with_color(color_enabled());
    terminal.enter_raw()?;
    let mut guard = TerminalGuard {
        terminal,
        restored: false,
    };
    let result = session_loop(&mut *guard.terminal, &mut session);
    // Restore before returning, so errors cannot be reported in raw mode.
    let restored = guard.restore();
    match (result, restored) {
        (Ok(outcome), Ok(())) => Ok(outcome),
        (Err(e), _) => Err(e),
        (Ok(_), Err(e)) => Err(e),
    }
}

fn session_loop(terminal: &mut dyn Terminal, session: &mut Session) -> io::Result<SessionResult> {
    // The UI draws its own cursor; hide hardware cursor and restore it later.
    terminal.set_cursor_visible(false)?;
    let mut painted = 0usize;
    let result = paint_frames(terminal, session, &mut painted);
    // Best-effort erase on every exit, including read failure.
    let _ = terminal.rewind(painted);
    let _ = terminal.clear();
    result
}

/// Paint frames until the operator decides; caller owns cleanup on all exits.
fn paint_frames(
    terminal: &mut dyn Terminal,
    session: &mut Session,
    painted: &mut usize,
) -> io::Result<SessionResult> {
    loop {
        let (width, height) = terminal.size()?;
        // A mid-session resize below the session's own floor cannot show the
        // status line and a candidate row. Stop cleanly instead of painting a
        // clipped frame whose keys could still commit a hidden selection.
        if (width as usize) < MIN_FRAME_WIDTH || (height as usize) < MIN_SESSION_HEIGHT {
            return Ok(SessionResult::Cancelled);
        }
        session.set_size(width, height);
        let frame = session.frame();
        if *painted > 0 {
            terminal.rewind(*painted)?;
        }
        terminal.draw(&frame)?;
        *painted = frame.len();
        match session.on_key(terminal.read_key()?) {
            Outcome::Continue => {}
            Outcome::Commit(roots) => return Ok(SessionResult::Selected(roots)),
            Outcome::Quit => return Ok(SessionResult::Cancelled),
        }
    }
}

/// Exact frame bytes. In raw mode `\n` is a linefeed without carriage
/// return, so every line starts with `\r` to keep painted rows and rewind
/// geometry aligned. Pure for byte-level tests without a pty.
fn frame_bytes(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push('\r');
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn clear_bytes() -> String {
    "\u{1b}[J".to_string()
}

/// Return to column zero before moving up (which preserves the column), then
/// erase the frame. Never emit `MoveUp(0)`: terminals interpret `CSI 0 A` as up.
fn rewind_bytes(lines: usize) -> String {
    let mut out = String::new();
    if lines > 0 {
        // `ESC[1G` is column one, which is the first: the sequence is 1-based.
        out.push_str("\u{1b}[1G");
        out.push_str(&format!("\u{1b}[{lines}A"));
    }
    out.push_str(&clear_bytes());
    out
}

pub struct CrosstermTerminal;

impl Terminal for CrosstermTerminal {
    fn enter_raw(&mut self) -> io::Result<()> {
        crossterm::terminal::enable_raw_mode()
    }

    fn restore(&mut self) -> io::Result<()> {
        crossterm::terminal::disable_raw_mode()
    }

    fn read_key(&mut self) -> io::Result<Key> {
        normalize_event(crossterm::event::read())
    }

    fn size(&mut self) -> io::Result<(u16, u16)> {
        crossterm::terminal::size()
    }

    fn rewind(&mut self, lines: usize) -> io::Result<()> {
        let mut out = io::stdout();
        out.write_all(rewind_bytes(lines).as_bytes())?;
        out.flush()
    }

    fn set_cursor_visible(&mut self, visible: bool) -> io::Result<()> {
        let mut out = io::stdout();
        if visible {
            crossterm::execute!(out, crossterm::cursor::Show)?;
        } else {
            crossterm::execute!(out, crossterm::cursor::Hide)?;
        }
        out.flush()
    }

    fn clear(&mut self) -> io::Result<()> {
        let mut out = io::stdout();
        out.write_all(clear_bytes().as_bytes())?;
        out.flush()
    }

    fn draw(&mut self, lines: &[String]) -> io::Result<()> {
        let mut out = io::stdout();
        out.write_all(frame_bytes(lines).as_bytes())?;
        out.flush()
    }
}

/// Map one terminal event onto the session's normalized vocabulary.
///
/// A *read failure* is not an unbound key: it is the terminal going away.
/// Swallowing it would spin the session in a busy loop, repainting frames at
/// full speed with nothing left to read.
fn normalize_event(event: Result<crossterm::event::Event, io::Error>) -> io::Result<Key> {
    match event {
        Ok(crossterm::event::Event::Key(key)) => Ok(normalize(key)),
        // Resize, focus, mouse, and paste carry no binding, but all of them
        // mean the next frame should be repainted at the new geometry. The
        // driver re-measures before every frame, so mapping them to
        // `Ignored` is both correct and sufficient.
        Ok(_) => Ok(Key::Ignored),
        Err(e) => Err(e),
    }
}

/// Map one crossterm key onto the session's normalized vocabulary.
///
/// `Ctrl-C` is bound before any other examination, so `Ctrl-C` in INS mode
/// quits rather than typing a control character into the filter.
fn normalize(event: crossterm::event::KeyEvent) -> Key {
    use crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    // Windows terminals report a Release event for every physical key. Only a
    // Press or a Repeat is a key press; treating Release as a second press
    // would toggle twice and defeat the two-step exit.
    if event.kind == KeyEventKind::Release {
        return Key::Ignored;
    }
    if event.modifiers.contains(KeyModifiers::CONTROL) {
        return match event.code {
            KeyCode::Char('c') | KeyCode::Char('C') => Key::CtrlC,
            _ => Key::Ignored,
        };
    }
    match event.code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Esc => Key::Esc,
        KeyCode::Enter => Key::Enter,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Char(' ') => Key::Space,
        KeyCode::Char(c) => Key::Char(c),
        _ => Key::Ignored,
    }
}

///
/// This is the only entry point production code needs. The TTY precondition is
/// checked here so that a redirected `-i` fails as a typed usage error rather
/// than driving a session whose keystrokes are going somewhere else.
///
/// An empty candidate set is settled *before* that precondition: there is no
/// session to drive, so there is nothing a terminal could be needed for. It is
/// a plain negative result, not a usage error — the same scope cleaned without
/// `-i` reports zero units and exits 0, and the two spellings of one scope
/// must agree.
pub fn run_interactive(candidates: Vec<CleanupCandidate>) -> Result<SessionResult, String> {
    if candidates.is_empty() {
        return Ok(SessionResult::NothingToClean);
    }
    ensure_interactive_terminal(
        std::io::stdin().is_terminal(),
        std::io::stdout().is_terminal(),
    )
    .map_err(|reason| {
        format!(
            "interactive selection requires a terminal ({reason}); \
             drop -i to clean without choosing interactively, or \
             use `cargo cleanme scan` to inspect the same units read-only"
        )
    })?;
    drive(&mut CrosstermTerminal, candidates)
        .map_err(|e| format!("interactive selection failed: {e}"))
}

/// Test helper to render the current frame as one string.
/// Render a session's current frame to a single string. Test and diagnostic
/// [`Session`], so the state machine stays a pure function of its own state.
pub fn render_to_string(session: &Session) -> String {
    let mut out = String::new();
    for (i, line) in session.frame().iter().enumerate() {
        if i > 0 {
            let _ = writeln!(out);
        }
        let _ = write!(out, "{line}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::OutputOwnershipClass;
    use std::collections::VecDeque;
    use std::panic::AssertUnwindSafe;

    fn private(path: &str) -> CleanupCandidate {
        CleanupCandidate {
            root: PathBuf::from(path),
            bytes: 1024,
            ownership: OutputOwnershipClass::PrivateBounded,
        }
    }

    fn sample() -> Vec<CleanupCandidate> {
        vec![
            private("/home/u/projects/alpha"),
            private("/home/u/projects/beta"),
            CleanupCandidate {
                root: PathBuf::from("/home/u/projects/gamma"),
                bytes: 4096,
                ownership: OutputOwnershipClass::Shared,
            },
        ]
    }

    fn session() -> Session {
        Session::new(sample()).with_size(80, 20)
    }

    /// Feed keys until the session leaves `Continue`.
    fn press(s: &mut Session, keys: &[Key]) -> Outcome {
        let mut last = Outcome::Continue;
        for key in keys {
            last = s.on_key(key.clone());
            if last != Outcome::Continue {
                break;
            }
        }
        last
    }

    /// Type a filter in INS, then return to NOR.
    fn filter(s: &mut Session, needle: &str) {
        press(s, &[Key::Char('i')]);
        press(s, &needle.chars().map(Key::Char).collect::<Vec<_>>());
        press(s, &[Key::Esc]);
    }

    // --- initial state ---------------------------------------------------

    #[test]
    fn starts_in_normal_mode_with_nothing_selected() {
        let s = session();
        assert_eq!(s.mode(), Mode::Normal);
        assert_eq!(s.selected_count(), 0);
        assert_eq!(s.selected_bytes(), 0);
        assert_eq!(s.cursor_candidate(), None, "row 0 is the all-toggle");
    }

    // --- navigation ------------------------------------------------------

    #[test]
    fn arrows_and_vim_keys_move_the_cursor_identically() {
        let mut arrows = session();
        let mut vim = session();
        press(&mut arrows, &[Key::Down, Key::Down]);
        press(&mut vim, &[Key::Char('j'), Key::Char('j')]);
        assert_eq!(arrows.cursor_candidate(), vim.cursor_candidate());
        assert_eq!(arrows.cursor_candidate(), Some(1));
        press(&mut arrows, &[Key::Up]);
        press(&mut vim, &[Key::Char('k')]);
        assert_eq!(arrows.cursor_candidate(), vim.cursor_candidate());
    }

    #[test]
    fn the_cursor_stops_at_both_ends() {
        let mut s = session();
        press(&mut s, &[Key::Up, Key::Up, Key::Up]);
        assert_eq!(s.cursor_candidate(), None, "cannot move above the all-row");
        for _ in 0..10 {
            press(&mut s, &[Key::Down]);
        }
        assert_eq!(
            s.cursor_candidate(),
            Some(2),
            "cannot move past the last candidate"
        );
    }

    // --- selection -------------------------------------------------------

    #[test]
    fn space_toggles_the_row_under_the_cursor_only() {
        let mut s = session();
        press(&mut s, &[Key::Down, Key::Space]);
        assert_eq!(s.selected_count(), 1);
        assert_eq!(s.selected_bytes(), 1024);
        press(&mut s, &[Key::Space]);
        assert_eq!(s.selected_count(), 0, "space on the same row unchecks it");
    }

    #[test]
    fn the_all_row_checks_every_candidate_including_filtered_ones() {
        let mut s = session();
        filter(&mut s, "alph");
        assert_eq!(
            s.candidate_count(),
            3,
            "the filter does not shrink the list"
        );
        // A toggle that obeyed the filter would check one unit and leave two
        // silently unchecked, which is the opposite of what "all" says.
        press(&mut s, &[Key::Space]);
        assert_eq!(s.selected_count(), 3);
        assert_eq!(s.selected_bytes(), 1024 + 1024 + 4096);
    }

    #[test]
    fn the_all_row_unchecks_everything_when_everything_is_checked() {
        let mut s = session();
        press(&mut s, &[Key::Space, Key::Space]);
        assert_eq!(s.selected_count(), 0);
        press(&mut s, &[Key::Space]);
        assert_eq!(s.selected_count(), 3);
        press(&mut s, &[Key::Space]);
        assert_eq!(s.selected_count(), 0);
    }

    // --- modes -----------------------------------------------------------

    #[test]
    fn i_enters_insert_mode_and_esc_returns_keeping_the_filter() {
        let mut s = session();
        press(&mut s, &[Key::Char('i')]);
        assert_eq!(s.mode(), Mode::Insert);
        press(&mut s, &[Key::Char('b'), Key::Char('e')]);
        assert_eq!(s.filter(), "be");
        press(&mut s, &[Key::Esc]);
        assert_eq!(s.mode(), Mode::Normal);
        assert_eq!(s.filter(), "be", "the filter survives the mode change");
    }

    #[test]
    fn insert_mode_types_keys_that_are_nor_commands() {
        let mut s = session();
        press(&mut s, &[Key::Char('i')]);
        // 'q', 'j', 'k', and space are NOR commands. In INS they are text.
        press(&mut s, &[Key::Char('q'), Key::Char('j'), Key::Char('k')]);
        press(&mut s, &[Key::Space]);
        assert_eq!(s.mode(), Mode::Insert);
        assert_eq!(s.filter(), "qjk ");
        assert_eq!(
            s.selected_count(),
            0,
            "space typed a character; it did not toggle a row"
        );
    }

    #[test]
    fn a_filter_can_contain_a_space_because_paths_can() {
        let mut s = Session::new(vec![
            private("/home/u/my projects/alpha"),
            private("/home/u/projects/beta"),
        ])
        .with_size(80, 20);
        filter(&mut s, "my proj");
        assert_eq!(s.selected_count(), 0);
        press(&mut s, &[Key::Down, Key::Space]);
        let Outcome::Commit(roots) = s.on_key(Key::Enter) else {
            panic!("the only match must be committable");
        };
        assert_eq!(roots, vec![PathBuf::from("/home/u/my projects/alpha")]);
    }

    // --- exit ------------------------------------------------------------

    #[test]
    fn q_quits_from_normal_but_types_in_insert() {
        let mut s = session();
        assert_eq!(press(&mut s, &[Key::Char('q')]), Outcome::Quit);

        let mut s = session();
        press(&mut s, &[Key::Char('i')]);
        assert_eq!(press(&mut s, &[Key::Char('q')]), Outcome::Continue);
        assert_eq!(s.filter(), "q");
    }

    #[test]
    fn ctrl_c_quits_from_either_mode() {
        let mut s = session();
        press(&mut s, &[Key::Char('i'), Key::Char('x')]);
        assert_eq!(press(&mut s, &[Key::CtrlC]), Outcome::Quit);

        let mut s = session();
        assert_eq!(press(&mut s, &[Key::CtrlC]), Outcome::Quit);
    }

    #[test]
    fn two_escapes_exit_and_one_does_not() {
        let mut s = session();
        assert_eq!(press(&mut s, &[Key::Esc]), Outcome::Continue);
        assert_eq!(press(&mut s, &[Key::Esc]), Outcome::Quit);
    }

    #[test]
    fn a_pending_exit_is_cancelled_by_navigating_away() {
        let mut s = session();
        press(&mut s, &[Key::Esc, Key::Down]);
        assert_eq!(press(&mut s, &[Key::Esc]), Outcome::Continue);
        assert_eq!(press(&mut s, &[Key::Esc]), Outcome::Quit);
    }

    // --- commit ----------------------------------------------------------

    #[test]
    fn enter_commits_the_checked_roots_in_candidate_order() {
        let mut s = session();
        press(
            &mut s,
            &[Key::Down, Key::Space, Key::Down, Key::Down, Key::Space],
        );
        let Outcome::Commit(roots) = s.on_key(Key::Enter) else {
            panic!("enter on a non-empty selection must commit");
        };
        assert_eq!(
            roots,
            vec![
                PathBuf::from("/home/u/projects/alpha"),
                PathBuf::from("/home/u/projects/gamma"),
            ]
        );
    }

    #[test]
    fn enter_with_nothing_selected_stays_in_the_session() {
        // The silent no-op: a run that reports success it never performed. An
        // empty commit must leave the operator holding their list.
        let mut s = session();
        assert_eq!(press(&mut s, &[Key::Enter]), Outcome::Continue);
        assert_eq!(s.mode(), Mode::Normal);
        assert_eq!(press(&mut s, &[Key::Enter, Key::Enter]), Outcome::Continue);
    }

    #[test]
    fn enter_in_insert_mode_commits_too() {
        let mut s = session();
        press(&mut s, &[Key::Space]);
        press(&mut s, &[Key::Char('i')]);
        let Outcome::Commit(roots) = s.on_key(Key::Enter) else {
            panic!("enter must commit from INS as well");
        };
        assert_eq!(roots.len(), 3);
    }

    // --- filtering -------------------------------------------------------

    #[test]
    fn filtering_never_discards_an_existing_selection() {
        let mut s = session();
        press(&mut s, &[Key::Down, Key::Down, Key::Space]);
        assert_eq!(s.selected_count(), 1);
        filter(&mut s, "be");
        assert_eq!(s.selected_count(), 1, "beta was checked before the filter");
        filter(&mut s, "alph");
        assert_eq!(s.selected_count(), 1, "still beta, not alpha");
        assert_eq!(s.selected_bytes(), 1024);
    }

    #[test]
    fn filtering_is_case_insensitive_and_matches_the_full_path() {
        let mut s = session();
        filter(&mut s, "PROJ");
        assert_eq!(s.visible_count(), 3, "'PROJ' matches all three roots");
        // The filter matches the *full path*, even though a row is named by
        // the shortest suffix that identifies it. A filter that only matched
        // the displayed name would silently stop finding workspaces.
        let mut fresh = session();
        filter(&mut fresh, "/home/u/projects");
        assert_eq!(
            fresh.visible_count(),
            3,
            "the filter must still match the full path"
        );
        let frame = render_to_string(&fresh);
        assert!(
            frame.contains("alpha") && frame.contains("beta") && frame.contains("gamma"),
            "the rows are named by their shortest unique suffix: {frame}"
        );
    }

    #[test]
    fn a_filter_matching_nothing_renders_an_explicit_empty_row() {
        let mut s = session();
        filter(&mut s, "zz");
        let frame = s.frame();
        assert!(
            frame.iter().any(|l| l.contains("no workspace matches")),
            "an empty result set must say so, not render blank: {frame:?}"
        );
        assert_eq!(press(&mut s.clone(), &[Key::Enter]), Outcome::Continue);
    }

    /// The empty-result row is truncated to prevent wrapping and erase residue.
    #[test]
    fn the_empty_result_row_is_truncated_to_the_frame_width() {
        for w in [20u16, 24, 30, 36, 37, 40] {
            let mut s = Session::new(sample()).with_color(false).with_size(w, 8);
            filter(&mut s, "zz");
            let frame = s.frame();
            for line in &frame {
                assert!(
                    visible_width(line) <= w as usize,
                    "line overflows {w} columns: {line:?}"
                );
            }
            let mut tiny = TinyTerminal::new(10, w as usize);
            tiny.feed(&frame_bytes(&frame));
            tiny.feed(&rewind_bytes(frame.len()));
            for row in 0..8 {
                assert_eq!(
                    tiny.row_text(row),
                    "",
                    "row {row} survived the erase at {w} columns: {frame:?}"
                );
            }
        }
    }

    /// Mixed candidate sets retain ownership marks even without color.
    #[test]
    fn the_ownership_column_survives_every_legal_terminal_width() {
        let candidates = sample();
        let private_candidate = private("/home/u/projects/alpha");
        let shared_candidate = candidates
            .iter()
            .find(|c| !c.provably_private())
            .expect("the sample set carries a shared candidate");
        for w in MIN_FRAME_WIDTH as u16..=60 {
            let s = Session::new(sample()).with_color(false).with_size(w, 12);
            let columns = s.columns();
            if (w as usize) > LEAD_WIDTH {
                assert!(
                    columns.own > 0,
                    "the ownership column vanished at {w} columns: {columns:?}"
                );
                let private_cell = ownership_cell(&private_candidate, &columns);
                let shared_cell = ownership_cell(shared_candidate, &columns);
                assert_ne!(
                    private_cell, shared_cell,
                    "an inventory-only unit must not look cleanable at {w} columns"
                );
                assert!(
                    !shared_cell.trim().is_empty(),
                    "the inventory-only unit carries no marking at {w} columns"
                );
            }
        }
    }

    /// Every rendered row fits the frame, even at narrow widths.
    #[test]
    fn a_narrow_frame_still_fits_its_rows() {
        for w in MIN_FRAME_WIDTH as u16..=60 {
            let mut s = Session::new(sample()).with_color(true).with_size(w, 12);
            // The cursor starts on the all-row, which takes the plain path.
            press(&mut s, &[Key::Down]);
            for line in s.frame() {
                assert!(
                    visible_width(&line) <= w as usize,
                    "line overflows {w} columns: {line:?}"
                );
            }
        }
    }

    /// The styled all-toggle row also fits after truncation.
    #[test]
    fn the_coloured_all_row_fits_the_frame() {
        for w in MIN_FRAME_WIDTH as u16..=20 {
            let mut s = Session::new(sample()).with_color(true).with_size(w, 12);
            // The cursor starts on the all-row, which takes the plain path.
            press(&mut s, &[Key::Down]);
            for line in s.frame() {
                assert!(
                    visible_width(&line) <= w as usize,
                    "line overflows {w} columns: {line:?}"
                );
            }
        }
    }

    #[test]
    fn backspace_edits_the_filter_and_widens_the_result_set() {
        let mut s = session();
        press(
            &mut s,
            &[
                Key::Char('i'),
                Key::Char('a'),
                Key::Char('l'),
                Key::Backspace,
            ],
        );
        assert_eq!(s.filter(), "a");
        press(&mut s, &[Key::Backspace]);
        assert_eq!(s.filter(), "");
        press(&mut s, &[Key::Backspace]);
        assert_eq!(s.filter(), "", "backspace on an empty field is a no-op");
    }

    #[test]
    fn editing_the_filter_parks_the_cursor_on_the_all_row() {
        let mut s = session();
        press(&mut s, &[Key::Down, Key::Down]);
        assert_eq!(s.cursor_candidate(), Some(1));
        press(&mut s, &[Key::Char('i'), Key::Char('b'), Key::Esc]);
        assert_eq!(
            s.cursor_candidate(),
            None,
            "a cursor carried across a changing result set would point at a different unit"
        );
    }

    // --- rendering -------------------------------------------------------

    #[test]
    fn rows_annotate_ownership_so_an_inventory_only_unit_is_not_mistaken_for_a_candidate() {
        let frame = render_to_string(&session());
        assert!(frame.contains("private"), "alpha/beta are private: {frame}");
        assert!(
            frame.contains("shared"),
            "gamma is a shared artifact directory and still selectable: {frame}"
        );
    }

    #[test]
    fn the_all_row_states_its_own_arithmetic() {
        let mut s = session();
        press(&mut s, &[Key::Down, Key::Space]);
        let frame = render_to_string(&s);
        assert!(frame.contains("1 selected of 3"), "{frame}");
        assert!(
            frame.contains("[-] all"),
            "partial selection is shown: {frame}"
        );
        press(&mut s, &[Key::Up, Key::Space]);
        let frame = render_to_string(&s);
        assert!(frame.contains("3 selected of 3"), "{frame}");
        assert!(
            frame.contains("[x] all"),
            "full selection is shown: {frame}"
        );
    }

    #[test]
    fn the_status_line_shows_the_filter_in_both_modes_and_the_armed_exit_in_nor() {
        let mut s = session();
        filter(&mut s, "be");
        assert!(render_to_string(&s).contains("NOR  filter: be"));

        press(&mut s, &[Key::Esc]);
        let frame = render_to_string(&s);
        assert!(
            frame.contains("Esc again to exit"),
            "the armed exit must be visible before it fires: {frame}"
        );

        press(&mut s, &[Key::Char('i')]);
        let frame = render_to_string(&s);
        assert!(frame.contains("INS  filter: be"), "{frame}");
        assert!(
            !frame.contains("Esc again to exit"),
            "entering INS disarms the pending exit: {frame}"
        );
    }

    /// The frame fits in both axes. Occupied rows are `lines + 1` because the
    /// trailing newline advances the cursor; allowing that to reach terminal
    /// height would scroll the frame and operator scrollback.
    #[test]
    fn the_frame_fits_the_terminal_in_both_axes() {
        for (w, h) in [
            (6u16, 1u16),
            (6, 5),
            (12, 3),
            (20, 6),
            (24, 8),
            (30, 4),
            (39, 24),
            (40, 9),
            (80, 24),
            (200, 60),
        ] {
            let frame = Session::new(sample()).with_size(w, h).frame();
            // The rows the frame occupies: one more than the lines it has.
            let occupied = frame.len() + 1;
            assert!(
                occupied <= (h as usize).max(1),
                "the frame occupies {occupied} rows and must not exceed the terminal's {h} at {w}x{h}"
            );
            assert!(
                frame.len() <= CHROME_LINES + PAGE_ROWS,
                "the frame must stay bounded at {w}x{h}: {} lines",
                frame.len()
            );
            for line in &frame {
                assert!(
                    visible_width(line) <= w as usize,
                    "line overflows {} at {w}x{h}: {line:?}",
                    w as usize
                );
            }
        }
    }

    /// Escape path controls before rendering so names cannot inject terminal
    /// commands or add physical rows beyond the measured frame geometry.
    #[test]
    fn a_control_character_in_a_path_is_escaped_and_the_frame_keeps_its_geometry() {
        let candidates = vec![
            private("/home/u/projects/we\nird"),
            private("/home/u/projects/es\x1b[31mc"),
            private("/home/u/projects/plain"),
        ];
        for (w, h) in [(20u16, 6u16), (40, 9), (80, 24)] {
            let frame = Session::new(candidates.clone())
                .with_color(false)
                .with_size(w, h)
                .frame();
            for line in &frame {
                assert!(
                    !line.chars().any(char::is_control),
                    "a raw control character reached the frame at {w}x{h}: {line:?}"
                );
            }
            // The geometry: one frame line is one physical row, so the bytes
            // the frame writes carry exactly one newline per line.
            let bytes = frame_bytes(&frame);
            assert_eq!(
                bytes.matches('\n').count(),
                frame.len(),
                "the frame must paint one row per line at {w}x{h}"
            );
            assert!(
                frame.iter().all(|line| visible_width(line) <= w as usize),
                "a line overflows {w} at {w}x{h}"
            );
        }
        // The escape is visible to the operator, not silently dropped.
        let frame = Session::new(candidates)
            .with_color(false)
            .with_size(80, 24)
            .frame();
        let text = frame.join("\n");
        assert!(
            text.contains("\\u{a}") && text.contains("\\u{1b}"),
            "the control characters must be shown escaped: {text:?}"
        );
    }

    /// Erasure removes the whole frame when every line occupies one row.
    #[test]
    fn the_erase_removes_every_row_the_frame_occupied() {
        for (w, h) in [(6u16, 5u16), (20, 6), (24, 8), (39, 24), (40, 9), (80, 24)] {
            let frame = Session::new(sample())
                .with_color(false)
                .with_size(w, h)
                .frame();
            let mut tiny = TinyTerminal::new(h as usize + 2, w as usize);
            tiny.feed(&frame_bytes(&frame));
            tiny.feed(&rewind_bytes(frame.len()));
            for row in 0..h as usize {
                assert_eq!(
                    tiny.row_text(row),
                    "",
                    "row {row} survived the erase at {w}x{h}: {frame:?}"
                );
            }
        }
    }

    #[test]
    fn a_terminal_too_small_for_the_list_is_refused() {
        assert!(ensure_interactive_geometry(80, 24).is_ok());
        assert!(ensure_interactive_geometry(20, 6).is_ok());
        let narrow = ensure_interactive_geometry(19, 24).unwrap_err();
        assert!(narrow.contains("too small"), "{narrow}");
        let short = ensure_interactive_geometry(80, 5).unwrap_err();
        assert!(short.contains("too small"), "{short}");
    }

    /// Narrow layouts drop reclaimable size before ownership and preserve the
    /// title, status, and candidate name.
    #[test]
    fn a_narrow_terminal_degrades_the_columns_and_keeps_the_title() {
        let wide = Session::new(sample())
            .with_color(false)
            .with_size(80, 20)
            .frame();
        assert!(
            wide.iter().any(|l| l.contains("RECLAIMABLE")),
            "the wide frame has the reclaimable column: {wide:?}"
        );

        let narrow = Session::new(sample())
            .with_color(false)
            .with_size(24, 12)
            .frame();
        assert!(
            !narrow.iter().any(|l| l.contains("RECLAIMABLE")),
            "the narrow frame drops the reclaimable column: {narrow:?}"
        );
        let text = narrow.join("\n");
        assert!(text.contains("reclaimable"), "the title survives: {text}");
        assert!(text.contains("NOR"), "the mode survives: {text}");
        assert!(text.contains("alpha"), "the name survives: {text}");
    }

    #[test]
    fn the_frame_does_not_grow_with_the_candidate_count() {
        let few: Vec<CleanupCandidate> = (0..3)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let many: Vec<CleanupCandidate> = (0..3000)
            .map(|i| private(&format!("/home/u/projects/p{i:04}")))
            .collect();
        let small = Session::new(few).with_size(100, 40).frame();
        let large = Session::new(many).with_size(100, 40).frame();
        assert_eq!(
            small.len(),
            CHROME_LINES + 3,
            "a short list shows no blank filler rows"
        );
        assert_eq!(
            large.len(),
            CHROME_LINES + PAGE_ROWS,
            "a long list stops at the page"
        );
        assert!(
            large.len() < 40,
            "the frame must not fill the terminal: {} lines",
            large.len()
        );
    }

    #[test]
    fn the_page_is_capped_by_the_terminal_height() {
        let many: Vec<CleanupCandidate> = (0..300)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        for h in [6u16, 8, 12, 20] {
            let frame = Session::new(many.clone()).with_size(80, h).frame();
            // The rows the frame occupies: one more than the lines it has.
            let occupied = frame.len() + 1;
            assert!(
                occupied <= h as usize,
                "the frame occupies {occupied} rows and must fit a {h}-row terminal"
            );
        }
    }

    #[test]
    fn a_long_display_name_is_truncated_from_the_left_not_the_right() {
        // Two workspaces with the same basename cannot be named by it, so the
        // label grows until it is long enough to be truncated.
        let long = format!("/{}/deep/project", "x".repeat(200));
        let other = format!("/{}/deep/project", "y".repeat(200));
        let s = Session::new(vec![private(&long), private(&other)]).with_size(60, 10);
        let frame = render_to_string(&s);
        assert!(frame.contains('…'), "{frame}");
        assert!(
            frame.contains(&PathBuf::from("deep").join("project").display().to_string()),
            "the distinguishing tail must survive: {frame}"
        );
    }

    #[test]
    fn scrolling_keeps_the_cursor_row_inside_the_viewport() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(60, 10);
        for _ in 0..30 {
            press(&mut s, &[Key::Down]);
        }
        let cursor = s.cursor_candidate().expect("cursor is on a candidate");
        let frame = render_to_string(&s);
        assert!(
            frame.contains(&format!("p{cursor:02}")),
            "the cursor's own row must be painted: {frame}"
        );
        // 29 of the 30 ups bring the cursor from row 30 to row 1, which is the
        // first candidate. Row 0 is the all-toggle, so stopping one short
        // lands on `p00` rather than off the top of the list.
        for _ in 0..29 {
            press(&mut s, &[Key::Up]);
        }
        assert_eq!(s.cursor_candidate(), Some(0));
    }

    #[test]
    fn scrolling_up_from_the_bottom_reaches_the_first_candidate() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(60, 10);
        for _ in 0..39 {
            press(&mut s, &[Key::Down]);
        }
        assert_eq!(s.cursor_candidate(), Some(38));
        for _ in 0..38 {
            press(&mut s, &[Key::Up]);
        }
        assert_eq!(s.cursor_candidate(), Some(0), "back at the first candidate");
        let frame = render_to_string(&s);
        assert!(frame.contains("p00"), "{frame}");
        assert!(
            !frame.contains("p38"),
            "the viewport followed the cursor home: {frame}"
        );
    }

    #[test]
    fn a_resize_keeps_the_selection_and_reclamps_the_cursor() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(60, 10);
        for _ in 0..20 {
            press(&mut s, &[Key::Down, Key::Space]);
        }
        assert_eq!(s.selected_count(), 20);
        s.set_size(200, 60);
        assert_eq!(s.selected_count(), 20, "a resize is not a reset");
        assert_eq!(s.mode(), Mode::Normal);
        assert_eq!(s.frame().len(), CHROME_LINES + PAGE_ROWS);
        assert!(s.frame().len() <= 60, "the frame still fits the terminal");
    }

    #[test]
    fn an_empty_candidate_list_still_renders_and_exits() {
        let mut s = Session::new(Vec::new()).with_size(60, 10);
        assert_eq!(s.frame().len(), CHROME_LINES + MIN_LIST_ROWS);
        assert_eq!(press(&mut s, &[Key::Enter]), Outcome::Continue);
        assert_eq!(press(&mut s, &[Key::Esc, Key::Esc]), Outcome::Quit);
        filter(&mut s, "anything");
        assert_eq!(s.frame().len(), CHROME_LINES + MIN_LIST_ROWS);
    }

    // --- driver lifecycle -------------------------------------------------

    /// A scripted terminal: hands out keys, records what it was told.
    struct FakeTerminal {
        keys: VecDeque<Key>,
        frames: Vec<Vec<String>>,
        raw: bool,
        /// Whether `enter_raw` was ever called. Lets a test assert the session
        /// was *genuinely* in raw mode when it panicked, rather than asserting
        /// a restore that happened without an enter.
        raw_before_panic: bool,
        restored: usize,
        cleared: usize,
        /// Every cursor-visibility call, in order.
        ///
        /// The whole sequence, not just the last value: "the cursor is hidden
        /// while the session runs and visible when it ends" is a claim about
        /// the *sequence*, and a last-value assertion cannot tell the
        /// difference between a session that hid it once and one that showed
        /// it on every frame.
        cursor_visibility: Vec<bool>,
    }

    impl FakeTerminal {
        fn new(keys: Vec<Key>) -> Self {
            Self {
                keys: keys.into(),
                frames: Vec::new(),
                raw: false,
                raw_before_panic: false,
                restored: 0,
                cleared: 0,
                cursor_visibility: Vec::new(),
            }
        }

        /// Whether the cursor was visible when the session ended.
        fn cursor_at_exit(&self) -> Option<bool> {
            self.cursor_visibility.last().copied()
        }
    }

    impl Terminal for FakeTerminal {
        fn enter_raw(&mut self) -> io::Result<()> {
            self.raw = true;
            self.raw_before_panic = true;
            Ok(())
        }
        fn restore(&mut self) -> io::Result<()> {
            self.restored += 1;
            self.raw = false;
            Ok(())
        }
        fn read_key(&mut self) -> io::Result<Key> {
            Ok(self.keys.pop_front().unwrap_or(Key::Ignored))
        }
        fn size(&mut self) -> io::Result<(u16, u16)> {
            Ok((80, 20))
        }
        fn rewind(&mut self, _lines: usize) -> io::Result<()> {
            Ok(())
        }
        fn set_cursor_visible(&mut self, visible: bool) -> io::Result<()> {
            self.cursor_visibility.push(visible);
            Ok(())
        }
        fn clear(&mut self) -> io::Result<()> {
            self.cleared += 1;
            Ok(())
        }
        fn draw(&mut self, lines: &[String]) -> io::Result<()> {
            self.frames.push(lines.to_vec());
            Ok(())
        }
    }

    #[test]
    fn the_driver_restores_the_terminal_on_the_commit_path() {
        let mut term = FakeTerminal::new(vec![
            Key::Down,
            Key::Space,
            Key::Down,
            Key::Space,
            Key::Enter,
        ]);
        let result = drive(&mut term, sample()).unwrap();
        assert_eq!(
            result,
            SessionResult::Selected(vec![
                PathBuf::from("/home/u/projects/alpha"),
                PathBuf::from("/home/u/projects/beta"),
            ])
        );
        assert!(!term.raw, "the terminal must not be left in raw mode");
        assert_eq!(term.restored, 1);
        assert_eq!(term.cleared, 1, "the painted region is erased on exit");
    }

    #[test]
    fn the_driver_restores_the_terminal_on_the_quit_path() {
        let mut term = FakeTerminal::new(vec![Key::Char('q')]);
        assert_eq!(
            drive(&mut term, sample()).unwrap(),
            SessionResult::Cancelled
        );
        assert!(!term.raw);
        assert_eq!(term.restored, 1);
        assert_eq!(term.cleared, 1);
    }

    /// Cursor visibility is independent of raw mode and must be restored on
    /// every exit path.
    #[test]
    fn the_cursor_is_visible_again_when_the_session_ends() {
        let paths: [&[Key]; 3] = [
            &[Key::Char('q')],
            &[Key::Down, Key::Space, Key::Enter],
            &[Key::Char('i'), Key::Char('x'), Key::Esc, Key::Char('q')],
        ];
        for keys in paths {
            let mut term = FakeTerminal::new(keys.to_vec());
            drive(&mut term, sample()).unwrap();
            assert_eq!(
                term.cursor_at_exit(),
                Some(true),
                "the cursor must be visible when the session ends: {keys:?}"
            );
        }
    }

    /// Hide the unrelated hardware cursor throughout; the TUI marks selection
    /// in NOR and draws its caret in INS, then restores hardware visibility.
    /// The test checks every visibility event, not only the final state.
    #[test]
    fn the_hardware_cursor_stays_hidden_for_the_whole_session() {
        let mut term = FakeTerminal::new(vec![
            Key::Char('i'),
            Key::Char('x'),
            Key::Esc,
            Key::Char('q'),
        ]);
        drive(&mut term, sample()).unwrap();
        assert!(
            term.frames.len() >= 3,
            "insert mode should have painted at least one frame: {}",
            term.frames.len()
        );
        let (during, after) = term
            .cursor_visibility
            .split_at(term.cursor_visibility.len().saturating_sub(1));
        assert!(
            during.iter().all(|visible| !*visible),
            "the cursor must be hidden while the session runs: {:?}",
            term.cursor_visibility
        );
        assert_eq!(after, &[true], "and shown again when it ends");
    }

    #[test]
    fn the_driver_repaints_in_place_without_an_alternate_screen() {
        let mut term = FakeTerminal::new(vec![Key::Down, Key::Down, Key::Char('q')]);
        drive(&mut term, sample()).unwrap();
        assert!(term.frames.len() >= 3, "each key repaints");
        for frame in &term.frames {
            assert_eq!(
                frame.len(),
                CHROME_LINES + 3,
                "every frame is the same bounded shape"
            );
            assert!(
                frame.len() < 20,
                "the frame must not fill the terminal: {} lines",
                frame.len()
            );
        }
    }

    struct ResizingTerminal {
        inner: FakeTerminal,
        sizes: VecDeque<(u16, u16)>,
        current: (u16, u16),
        painted_widths: Vec<usize>,
    }
    impl Terminal for ResizingTerminal {
        fn enter_raw(&mut self) -> io::Result<()> {
            self.inner.enter_raw()
        }
        fn restore(&mut self) -> io::Result<()> {
            self.inner.restore()
        }
        fn read_key(&mut self) -> io::Result<Key> {
            self.inner.read_key()
        }
        fn size(&mut self) -> io::Result<(u16, u16)> {
            self.current = self
                .sizes
                .pop_front()
                .or_else(|| self.sizes.back().copied())
                .unwrap_or((80, 20));
            Ok(self.current)
        }
        fn rewind(&mut self, l: usize) -> io::Result<()> {
            self.inner.rewind(l)
        }
        fn set_cursor_visible(&mut self, v: bool) -> io::Result<()> {
            self.inner.set_cursor_visible(v)
        }
        fn clear(&mut self) -> io::Result<()> {
            self.inner.clear()
        }
        fn draw(&mut self, l: &[String]) -> io::Result<()> {
            self.painted_widths.push(self.current.0 as usize);
            self.inner.draw(l)
        }
    }

    #[test]
    fn a_mid_session_resize_below_the_session_height_cancels_before_a_commit_key() {
        for height in [MIN_SESSION_HEIGHT as u16 - 1, 1] {
            let mut term = ResizingTerminal {
                inner: FakeTerminal::new(vec![Key::Down, Key::Enter]),
                sizes: VecDeque::from([(80, 20), (80, height)]),
                current: (80, 20),
                painted_widths: Vec::new(),
            };
            assert_eq!(
                drive(&mut term, sample()).unwrap(),
                SessionResult::Cancelled,
                "height {height} is below the session floor"
            );
            assert_eq!(
                term.inner.frames.len(),
                1,
                "height {height}: no clipped frame is painted"
            );
            assert!(
                term.painted_widths.iter().all(|w| *w >= MIN_FRAME_WIDTH),
                "height {height}: no frame is painted after the resize"
            );
            assert!(!term.inner.raw, "height {height}: the terminal is restored");
            assert_eq!(term.inner.restored, 1);
            assert_eq!(term.inner.cleared, 1);
        }
    }

    #[test]
    fn a_mid_session_resize_below_the_frame_floor_stops_without_painting() {
        let mut term = ResizingTerminal {
            inner: FakeTerminal::new(vec![Key::Ignored]),
            sizes: VecDeque::from([(80, 20), (5, 20)]),
            current: (80, 20),
            painted_widths: Vec::new(),
        };
        assert_eq!(
            drive(&mut term, sample()).unwrap(),
            SessionResult::Cancelled,
            "a terminal resized below the frame floor ends the session cleanly"
        );
        assert_eq!(
            term.inner.frames.len(),
            1,
            "the tiny frame is never painted"
        );
        assert!(
            term.painted_widths.iter().all(|w| *w >= MIN_FRAME_WIDTH),
            "no frame wider than the terminal was painted: {:?}",
            term.painted_widths
        );
        assert!(!term.inner.raw, "the terminal is restored");
        assert_eq!(term.inner.restored, 1);
        assert_eq!(term.inner.cleared, 1);
    }

    #[test]
    fn a_read_failure_restores_the_terminal_and_propagates() {
        struct FailingRead {
            inner: FakeTerminal,
        }
        impl Terminal for FailingRead {
            fn enter_raw(&mut self) -> io::Result<()> {
                self.inner.enter_raw()
            }
            fn restore(&mut self) -> io::Result<()> {
                self.inner.restore()
            }
            fn read_key(&mut self) -> io::Result<Key> {
                Err(io::Error::other("device disappeared"))
            }
            fn size(&mut self) -> io::Result<(u16, u16)> {
                self.inner.size()
            }
            fn rewind(&mut self, l: usize) -> io::Result<()> {
                self.inner.rewind(l)
            }
            fn set_cursor_visible(&mut self, v: bool) -> io::Result<()> {
                self.inner.set_cursor_visible(v)
            }
            fn clear(&mut self) -> io::Result<()> {
                self.inner.clear()
            }
            fn draw(&mut self, l: &[String]) -> io::Result<()> {
                self.inner.draw(l)
            }
        }
        let mut term = FailingRead {
            inner: FakeTerminal::new(Vec::new()),
        };
        assert!(drive(&mut term, sample()).is_err());
        assert_eq!(term.inner.restored, 1);
        assert!(!term.inner.raw);
        assert_eq!(
            term.inner.cleared, 1,
            "the painted region is erased even when the session fails"
        );
    }

    #[test]
    fn the_guard_restores_when_dropped_during_unwind() {
        struct Harness {
            terminal: FakeTerminal,
        }
        let mut harness = Harness {
            terminal: FakeTerminal::new(Vec::new()),
        };
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let guard = TerminalGuard {
                terminal: &mut harness.terminal,
                restored: false,
            };
            guard.terminal.enter_raw().unwrap();
            panic!("boom");
        }));
        assert!(outcome.is_err());
        assert!(
            harness.terminal.raw_before_panic,
            "the session was genuinely in raw mode when it panicked"
        );
        assert_eq!(
            harness.terminal.restored, 1,
            "a panicking session must still restore the terminal"
        );
        assert!(!harness.terminal.raw);
    }

    #[test]
    fn the_guard_restores_exactly_once_even_when_restored_explicitly() {
        let mut term = FakeTerminal::new(Vec::new());
        {
            let mut guard = TerminalGuard {
                terminal: &mut term,
                restored: false,
            };
            guard.restore().unwrap();
            guard.restore().unwrap();
        }
        // `drive` restores explicitly and then `Drop` runs. A second
        // `disable_raw_mode` on a handle that has already reported itself
        // broken is not obviously safe.
        assert_eq!(term.restored, 1);
    }

    #[test]
    fn a_failing_restore_is_not_retried_on_drop() {
        struct FailingRestore {
            calls: usize,
        }
        impl Terminal for FailingRestore {
            fn enter_raw(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn restore(&mut self) -> io::Result<()> {
                self.calls += 1;
                Err(io::Error::other("terminal handle is gone"))
            }
            fn read_key(&mut self) -> io::Result<Key> {
                Ok(Key::Ignored)
            }
            fn size(&mut self) -> io::Result<(u16, u16)> {
                Ok((80, 20))
            }
            fn rewind(&mut self, _l: usize) -> io::Result<()> {
                Ok(())
            }
            fn set_cursor_visible(&mut self, _v: bool) -> io::Result<()> {
                Ok(())
            }
            fn clear(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn draw(&mut self, _l: &[String]) -> io::Result<()> {
                Ok(())
            }
        }
        let mut term = FailingRestore { calls: 0 };
        {
            let mut guard = TerminalGuard {
                terminal: &mut term,
                restored: false,
            };
            assert!(guard.restore().is_err());
        }
        assert_eq!(term.calls, 1, "an explicit failure must not be retried");
    }

    // --- the rendered surface ---------------------------------------------

    /// A minimal terminal emulator: enough of one to see where a frame lands.
    ///
    /// The two rules a frame writer has to respect in raw mode are the ones
    /// this models: a bare newline is a linefeed *without* a carriage return,
    /// and a character written in the last column leaves the cursor there
    /// until the next printable character wraps it.
    struct TinyTerminal {
        rows: usize,
        cols: usize,
        screen: Vec<Vec<char>>,
        row: usize,
        col: usize,
        pending_wrap: bool,
    }

    impl TinyTerminal {
        fn new(rows: usize, cols: usize) -> Self {
            Self {
                rows,
                cols,
                screen: vec![vec![' '; cols]; rows],
                row: 0,
                col: 0,
                pending_wrap: false,
            }
        }

        fn feed(&mut self, bytes: &str) {
            let mut chars = bytes.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\r' => {
                        self.col = 0;
                        self.pending_wrap = false;
                    }
                    '\n' => {
                        self.line_feed();
                        self.pending_wrap = false;
                    }
                    '\u{1b}' => {
                        // A CSI sequence: ESC [ params final.
                        for c in chars.by_ref() {
                            if c == '[' {
                                break;
                            }
                        }
                        let mut params = String::new();
                        for c in chars.by_ref() {
                            if !c.is_ascii_alphabetic() {
                                params.push(c);
                                continue;
                            }
                            match c {
                                'A' => {
                                    let n: usize = params.parse().unwrap_or(1);
                                    self.row = self.row.saturating_sub(n);
                                }
                                'G' => {
                                    let n: usize = params.parse().unwrap_or(1);
                                    self.col = n.saturating_sub(1).min(self.cols - 1);
                                }
                                'J' => self.erase_from_cursor(),
                                _ => {}
                            }
                            break;
                        }
                        self.pending_wrap = false;
                    }
                    _ => {
                        if self.pending_wrap {
                            self.line_feed();
                            self.col = 0;
                            self.pending_wrap = false;
                        }
                        self.screen[self.row][self.col] = c;
                        if self.col == self.cols - 1 {
                            self.pending_wrap = true;
                        } else {
                            self.col += 1;
                        }
                    }
                }
            }
        }

        fn line_feed(&mut self) {
            self.row += 1;
            if self.row >= self.rows {
                self.screen.remove(0);
                self.screen.push(vec![' '; self.cols]);
                self.row = self.rows - 1;
            }
        }

        fn erase_from_cursor(&mut self) {
            for c in self.col..self.cols {
                self.screen[self.row][c] = ' ';
            }
            for r in self.row + 1..self.rows {
                self.screen[r] = vec![' '; self.cols];
            }
        }

        fn row_text(&self, row: usize) -> String {
            self.screen[row]
                .iter()
                .collect::<String>()
                .trim_end()
                .to_string()
        }
    }

    /// Each frame line occupies exactly its claimed row: raw-mode linefeeds
    /// need a carriage return, or lines drift and rewind erases the wrong rows.
    #[test]
    fn the_frame_lands_on_the_rows_it_claims() {
        let candidates: Vec<CleanupCandidate> = (0..4)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let s = Session::new(candidates)
            .with_color(false)
            .with_size(100, 20);
        let frame = s.frame();
        let mut tiny = TinyTerminal::new(frame.len() + 2, 100);
        tiny.feed(&frame_bytes(&frame));
        for (i, line) in frame.iter().enumerate() {
            assert_eq!(
                tiny.row_text(i),
                line.trim_end(),
                "line {i} did not land on row {i}: {frame:?}"
            );
        }
        for i in frame.len()..tiny.rows {
            assert_eq!(
                tiny.row_text(i),
                "",
                "row {i} was painted outside the frame: {frame:?}"
            );
        }
    }

    #[test]
    fn a_repaint_replaces_the_frame_instead_of_stacking_under_it() {
        let candidates: Vec<CleanupCandidate> = (0..4)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(candidates)
            .with_color(false)
            .with_size(100, 20);
        let first = s.frame();
        let mut tiny = TinyTerminal::new(first.len() + 2, 100);
        tiny.feed(&frame_bytes(&first));
        // Move the cursor and check a row, so the second frame differs.
        press(&mut s, &[Key::Down, Key::Space]);
        let second = s.frame();
        tiny.feed(&rewind_bytes(second.len()));
        tiny.feed(&frame_bytes(&second));
        for (i, line) in second.iter().enumerate() {
            assert_eq!(
                tiny.row_text(i),
                line.trim_end(),
                "row {i} is stale: {second:?}"
            );
        }
        for i in second.len()..tiny.rows {
            assert_eq!(
                tiny.row_text(i),
                "",
                "row {i} was painted outside the frame: {second:?}"
            );
        }
    }

    #[test]
    fn every_line_of_a_frame_starts_with_a_carriage_return() {
        let frame = session().frame();
        let bytes = frame_bytes(&frame);
        let mut parts: Vec<&str> = bytes.split('\n').collect();
        parts.pop();
        assert_eq!(
            parts.len(),
            frame.len(),
            "one line of bytes per line of the frame"
        );
        for (i, part) in parts.iter().enumerate() {
            assert!(
                part.starts_with('\r'),
                "line {i} does not start with a carriage return: {part:?}"
            );
        }
    }

    // --- the status line --------------------------------------------------

    /// Keep the actionable exit hint visible beside a long filter.
    #[test]
    fn the_armed_exit_hint_survives_a_long_filter() {
        let mut s = session();
        filter(&mut s, "a-very-long-filter-that-fills-the-field");
        press(&mut s, &[Key::Esc]);
        let frame = render_to_string(&s);
        assert!(
            frame.contains("Esc again to exit"),
            "the armed hint must not be truncated away: {frame}"
        );
        assert!(
            frame.contains("a-very-long-filter"),
            "the filter must still be readable: {frame}"
        );
    }

    /// Keep the armed-exit hint visible at every admitted width; use its compact
    /// form below full width and let other fields give way.
    #[test]
    fn the_armed_exit_hint_is_visible_at_every_admitted_width() {
        for w in MIN_SESSION_WIDTH as u16..=40 {
            let mut s = Session::new(sample()).with_color(false).with_size(w, 12);
            let before = s.frame()[1].clone();
            press(&mut s, &[Key::Esc]);
            let after = s.frame()[1].clone();
            assert!(
                after.contains("Esc again"),
                "the armed hint must be readable at {w} columns: {after:?}"
            );
            assert_ne!(
                before, after,
                "arming the exit must change the status line at {w} columns"
            );
            for line in s.frame() {
                assert!(
                    visible_width(&line) <= w as usize,
                    "line overflows {w} columns: {line:?}"
                );
            }
        }
    }

    /// Keep filter content visible at every admitted width, before and after
    /// arming; the compact head and hint trade width, not the field itself.
    #[test]
    fn the_filter_stays_visible_at_narrow_admitted_widths_before_and_after_arming() {
        for w in MIN_SESSION_WIDTH as u16..=80 {
            let mut s = Session::new(sample()).with_color(false).with_size(w, 12);
            filter(&mut s, "be");
            let before = s.frame()[1].clone();
            assert!(
                before.contains("be"),
                "the filter must be visible before arming at {w} columns: {before:?}"
            );
            press(&mut s, &[Key::Esc]);
            let after = s.frame()[1].clone();
            assert!(
                after.contains("be"),
                "the filter must be visible after arming at {w} columns: {after:?}"
            );
        }
    }

    /// Arming changes only the reserved hint slot, not the filter position.
    #[test]
    fn arming_the_exit_does_not_resize_the_filter_field() {
        let mut s = session();
        filter(
            &mut s,
            "a-filter-long-enough-to-be-cut-at-one-width-and-not-the-other",
        );
        let before = s.frame()[1].clone();
        press(&mut s, &[Key::Esc]);
        let after = s.frame()[1].clone();
        let blanked = after.replace(ARMED_HINT, &" ".repeat(display_width(ARMED_HINT)));
        assert_eq!(
            blanked, before,
            "arming the exit must change nothing but the hint"
        );
    }

    /// A thousand candidates must not let the position indicator crowd the
    /// filter out of the narrowest admitted terminal.
    #[test]
    fn a_long_list_keeps_the_filter_visible_at_the_narrowest_admitted_width() {
        let candidates = || -> Vec<CleanupCandidate> {
            (0..1000)
                .map(|i| private(&format!("/home/u/projects/project-{i:04}")))
                .collect()
        };
        let mut s = Session::new(candidates())
            .with_color(false)
            .with_size(20, 12);
        filter(&mut s, "project");
        let before = s.frame()[1].clone();
        assert!(
            before.contains("proj"),
            "the filter must be visible before arming: {before:?}"
        );
        press(&mut s, &[Key::Esc]);
        let after = s.frame()[1].clone();
        assert!(
            after.contains("proj"),
            "the filter must stay visible after arming: {after:?}"
        );
        assert!(
            after.contains("Esc again"),
            "the armed hint must stay readable: {after:?}"
        );
        for line in s.frame() {
            assert!(
                visible_width(&line) <= 20,
                "line overflows 20 columns: {line:?}"
            );
        }

        // Moving into the list makes the compact position multi-digit.
        let mut s = Session::new(candidates())
            .with_color(false)
            .with_size(20, 12);
        filter(&mut s, "project");
        press(&mut s, &[Key::Home]);
        for _ in 0..9 {
            press(&mut s, &[Key::Down]);
        }
        press(&mut s, &[Key::Esc]);
        let armed = s.frame()[1].clone();
        assert!(
            armed.contains("pro") && armed.ends_with("10"),
            "a multi-digit position must not hide the filter: {armed:?}"
        );
        for line in s.frame() {
            assert!(
                visible_width(&line) <= 20,
                "line overflows 20 columns: {line:?}"
            );
        }

        // The last row's compact position is the widest and must be truncated
        // rather than push the filter away.
        let mut s = Session::new(candidates())
            .with_color(false)
            .with_size(20, 12);
        filter(&mut s, "project");
        press(&mut s, &[Key::End]);
        press(&mut s, &[Key::Esc]);
        let last = s.frame()[1].clone();
        assert!(
            last.contains("pr") && last.ends_with('…'),
            "the widest position must be truncated, not hide the filter: {last:?}"
        );
        assert!(
            last.contains("Esc again"),
            "the armed hint must stay readable: {last:?}"
        );
        for line in s.frame() {
            assert!(
                visible_width(&line) <= 20,
                "line overflows 20 columns: {line:?}"
            );
        }
    }

    // --- the width is measured in cells ------------------------------------

    /// Wide characters count as two terminal cells for frame geometry.
    #[test]
    fn a_wide_character_is_two_cells_wide() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("プロジェクト"), 12);
        assert_eq!(display_width(&truncate("プロジェクト", 5)), 5);
        assert_eq!(display_width(&truncate_end("プロジェクト", 5)), 5);
    }

    /// Wide emoji, regional indicators, Tangut and standalone East Asian Wide
    /// symbols all count as two cells.
    #[test]
    fn wide_symbols_and_supplementary_planes_are_two_cells_wide() {
        for c in [
            '\u{1fa70}', // emoji extended-A
            '\u{1f1e6}', // regional indicator
            '\u{1f1fa}',
            '\u{1f004}', // mahjong tile
            '\u{17000}', // Tangut ideograph
            '\u{16fe0}', // ideographic symbol
            '\u{1b000}', // Kana supplement
            '\u{231a}',  // watch
            '\u{2705}',  // white heavy check mark
            '\u{2b50}',  // white medium star
            '\u{26a1}',  // high voltage
        ] {
            assert_eq!(char_width(c), 2, "U+{:04X} must be two cells", c as u32);
        }
        assert_eq!(char_width('a'), 1);
        assert_eq!(char_width('\u{00e9}'), 1);
        assert_eq!(char_width('\u{0301}'), 0);
    }

    /// A wide-character path does not paint past the edge of the frame.
    #[test]
    fn a_wide_character_path_does_not_overflow_the_frame() {
        // Two candidates with the same basename, so the displayed name has to
        // keep the wide characters in it.
        let candidates = vec![private("/one/プロジェクト"), private("/two/プロジェクト")];
        let s = Session::new(candidates).with_size(60, 10);
        let frame = s.frame();
        for line in &frame {
            assert!(
                visible_width(line) <= 60,
                "a wide character painted past the edge: {line:?}"
            );
        }
    }

    // --- the terminal precondition -------------------------------------------

    #[test]
    fn a_redirected_stream_is_refused_before_raw_mode() {
        assert!(ensure_interactive_terminal(true, true).is_ok());
        assert_eq!(
            ensure_interactive_terminal(false, true),
            Err("standard input is not a terminal")
        );
        assert_eq!(
            ensure_interactive_terminal(true, false),
            Err("standard output is not a terminal")
        );
        assert!(ensure_interactive_terminal(false, false).is_err());
    }

    // --- key normalization ------------------------------------------------

    #[test]
    fn crossterm_keys_map_to_the_session_vocabulary() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let press = |code, mods| normalize(KeyEvent::new(code, mods));
        assert_eq!(press(KeyCode::Up, KeyModifiers::NONE), Key::Up);
        assert_eq!(press(KeyCode::Down, KeyModifiers::NONE), Key::Down);
        assert_eq!(press(KeyCode::Esc, KeyModifiers::NONE), Key::Esc);
        assert_eq!(press(KeyCode::Enter, KeyModifiers::NONE), Key::Enter);
        assert_eq!(
            press(KeyCode::Backspace, KeyModifiers::NONE),
            Key::Backspace
        );
        assert_eq!(press(KeyCode::Char(' '), KeyModifiers::NONE), Key::Space);
        assert_eq!(
            press(KeyCode::Char('x'), KeyModifiers::NONE),
            Key::Char('x')
        );
        assert_eq!(press(KeyCode::Char('c'), KeyModifiers::CONTROL), Key::CtrlC);
        assert_eq!(
            press(
                KeyCode::Char('C'),
                KeyModifiers::CONTROL | KeyModifiers::SHIFT
            ),
            Key::CtrlC,
            "Ctrl-Shift-C is still Ctrl-C"
        );
        assert_eq!(
            press(KeyCode::Char('q'), KeyModifiers::SHIFT),
            Key::Char('q'),
            "the terminal has already applied SHIFT; the payload is plain"
        );
        assert_eq!(press(KeyCode::F(5), KeyModifiers::NONE), Key::Ignored);
        assert_eq!(press(KeyCode::Tab, KeyModifiers::NONE), Key::Ignored);
    }

    #[test]
    fn release_events_are_ignored_and_presses_are_unchanged() {
        use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
        for code in [
            KeyCode::Char(' '),
            KeyCode::Down,
            KeyCode::Up,
            KeyCode::Char('x'),
            KeyCode::Backspace,
            KeyCode::Esc,
            KeyCode::Enter,
            KeyCode::Char('c'),
        ] {
            let release = normalize(KeyEvent::new_with_kind(
                code,
                KeyModifiers::NONE,
                KeyEventKind::Release,
            ));
            assert_eq!(
                release,
                Key::Ignored,
                "{code:?} Release must not become a second press"
            );
            let repeat = normalize(KeyEvent::new_with_kind(
                code,
                KeyModifiers::NONE,
                KeyEventKind::Repeat,
            ));
            assert_ne!(repeat, Key::Ignored, "{code:?} Repeat is still a key press");
        }
        let press = normalize(KeyEvent::new_with_kind(
            KeyCode::Char(' '),
            KeyModifiers::NONE,
            KeyEventKind::Press,
        ));
        assert_eq!(press, Key::Space);
    }

    /// A read failure is not an unbound key.
    ///
    /// Swallowing it would spin the session in a busy loop, repainting frames
    /// at full speed with nothing left to read.
    #[test]
    fn a_read_failure_is_not_an_unbound_key() {
        let failed = normalize_event(Err(io::Error::other("device disappeared")));
        assert!(
            failed.is_err(),
            "a read failure must propagate, not become an unbound key"
        );
        assert!(
            normalize_event(Ok(crossterm::event::Event::FocusGained)).is_ok(),
            "a focus event carries no binding and is not a failure"
        );
        assert_eq!(
            normalize_event(Ok(crossterm::event::Event::Key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char('q'),
                    crossterm::event::KeyModifiers::NONE
                )
            )))
            .unwrap(),
            Key::Char('q')
        );
    }

    // --- the empty candidate set -------------------------------------------

    /// Empty scope is a plain negative result, not a usage error, matching the
    /// non-interactive zero-unit result. No terminal is needed when no session
    /// will run.
    #[test]
    fn an_empty_candidate_set_is_a_plain_negative_result_not_a_usage_error() {
        assert_eq!(
            run_interactive(Vec::new()),
            Ok(SessionResult::NothingToClean),
            "an empty candidate set has one true sentence, and it is not an error"
        );
    }

    /// A non-empty selection still requires a terminal.
    #[test]
    fn a_non_empty_candidate_set_still_needs_a_terminal() {
        // The terminal precondition is checked inside `run_interactive`, and
        // the test process has no terminal on either stream.
        assert!(
            run_interactive(vec![private("/home/u/projects/alpha")]).is_err(),
            "a headless caller must not be able to drive a session"
        );
    }

    // --- the row is named, not spelled out --------------------------------

    #[test]
    fn a_row_is_named_by_the_shortest_suffix_that_identifies_it() {
        let candidates = vec![
            private("/home/u/projects/alpha"),
            private("/home/u/projects/beta"),
            private("/home/u/projects/gamma"),
        ];
        let labels = unique_labels(&candidates);
        assert_eq!(labels, vec!["alpha", "beta", "gamma"]);
    }

    #[test]
    fn a_colliding_basename_is_told_apart_by_more_of_the_path() {
        // Two workspaces called `x` must not be rendered as two rows called
        // `x`: the name has to grow until it identifies the row.
        //
        let candidates = vec![private("/a/x"), private("/b/x")];
        let labels = unique_labels(&candidates);
        assert_eq!(
            labels,
            vec![
                PathBuf::from("a").join("x").display().to_string(),
                PathBuf::from("b").join("x").display().to_string(),
            ]
        );
        assert_ne!(labels[0], labels[1]);
    }

    #[test]
    fn two_candidates_with_the_same_path_fall_back_to_the_whole_path() {
        let candidates = vec![private("/a/x"), private("/a/x")];
        let labels = unique_labels(&candidates);
        assert_eq!(labels, vec!["/a/x", "/a/x"]);
    }

    #[test]
    fn the_rendered_row_carries_the_short_name_not_the_whole_path() {
        let s = session();
        let frame = render_to_string(&s);
        assert!(frame.contains("alpha"), "{frame}");
        assert!(
            !frame.contains("/home/u/projects/alpha"),
            "the absolute path must not be spelled out on the row: {frame}"
        );
    }

    // --- the columns -----------------------------------------------------

    #[test]
    fn the_ownership_column_is_omitted_when_every_candidate_is_private() {
        let candidates = vec![
            private("/home/u/projects/alpha"),
            private("/home/u/projects/beta"),
        ];
        let s = Session::new(candidates).with_size(100, 20);
        let frame = render_to_string(&s);
        assert!(
            !frame.contains("private"),
            "a column that says the same word on every row carries no information: {frame}"
        );
        assert!(!frame.contains("OWNERSHIP"), "{frame}");
    }

    #[test]
    fn the_ownership_column_appears_when_the_set_is_mixed() {
        // A non-private row must not be mistaken for a candidate, so it says
        // so — even though every other row is private.
        let frame = render_to_string(&session());
        assert!(frame.contains("private"), "{frame}");
        assert!(
            frame.contains("shared"),
            "a shared row names its class: {frame}"
        );
        assert!(
            frame.contains("OWNER"),
            "the ownership column is present even when its header is truncated: {frame}"
        );
    }

    #[test]
    fn the_reclaimable_column_is_right_aligned() {
        let candidates = vec![
            CleanupCandidate {
                root: PathBuf::from("/home/u/projects/alpha"),
                bytes: 1024,
                ownership: OutputOwnershipClass::PrivateBounded,
            },
            CleanupCandidate {
                root: PathBuf::from("/home/u/projects/beta"),
                bytes: 1024 * 1024 * 1024,
                ownership: OutputOwnershipClass::PrivateBounded,
            },
        ];
        let s = Session::new(candidates).with_size(100, 20);
        let frame = s.frame();
        let ends: Vec<usize> = frame
            .iter()
            .filter(|l| l.contains("KiB") || l.contains("GiB"))
            .map(|l| visible_width(l.trim_end()))
            .collect();
        assert_eq!(ends.len(), 2, "both rows carry a size: {frame:?}");
        assert_eq!(ends[0], ends[1], "the sizes must line up: {frame:?}");
    }

    // --- the styling -----------------------------------------------------

    #[test]
    fn the_cursor_row_is_reverse_video() {
        let mut s = session();
        press(&mut s, &[Key::Down]);
        let frame = s.frame();
        let cursor_row = frame
            .iter()
            .find(|l| l.contains("alpha"))
            .expect("the cursor's row is painted");
        assert!(
            cursor_row.contains(ANSI_REVERSE),
            "the cursor's row must be findable at a glance: {cursor_row:?}"
        );
    }

    #[test]
    fn the_gutter_marks_the_edges_of_the_window() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(80, 20);
        // The page holds 15 rows, so the last candidate is off-screen.
        press(&mut s, &[Key::End]);
        let frame = s.frame();
        assert!(
            frame.iter().any(|l| l.contains("^ [ ]")),
            "the window's top edge must be marked: {frame:?}"
        );
        assert!(
            frame.iter().any(|l| l.contains("> [ ]")),
            "the cursor must be marked: {frame:?}"
        );
    }

    #[test]
    fn colour_can_be_turned_off() {
        let coloured = render_to_string(&session());
        assert!(
            coloured.contains('\u{1b}'),
            "the default surface carries ANSI styling"
        );
        let plain = render_to_string(&session().with_color(false));
        assert!(
            !plain.contains('\u{1b}'),
            "a surface with colour off must carry no escape sequences: {plain:?}"
        );
        assert!(
            plain.contains("alpha"),
            "turning colour off must not remove any content: {plain}"
        );
    }

    #[test]
    fn the_colour_decision_honours_no_color_and_a_dumb_terminal() {
        assert!(!color_enabled_with(
            Some(std::ffi::OsString::from("1")),
            None
        ));
        assert!(!color_enabled_with(None, Some("dumb".to_string())));
        assert!(color_enabled_with(None, Some("xterm-256color".to_string())));
        assert!(color_enabled_with(None, None));
    }

    // --- paging ----------------------------------------------------------

    #[test]
    fn paging_keys_move_the_cursor_by_a_page() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(80, 20);
        // The page holds 14 rows: the frame occupies one row more than the
        // lines it has, so a twenty-row terminal can hold nineteen lines of
        // frame, and five of them are chrome.
        press(&mut s, &[Key::PageDown]);
        assert_eq!(s.cursor_candidate(), Some(13));
        press(&mut s, &[Key::PageDown]);
        assert_eq!(s.cursor_candidate(), Some(27));
        press(&mut s, &[Key::PageUp]);
        assert_eq!(s.cursor_candidate(), Some(13));
    }

    #[test]
    fn home_and_end_jump_to_the_ends_of_the_list() {
        let many: Vec<CleanupCandidate> = (0..40)
            .map(|i| private(&format!("/home/u/projects/p{i:02}")))
            .collect();
        let mut s = Session::new(many).with_size(80, 20);
        press(&mut s, &[Key::End]);
        assert_eq!(s.cursor_candidate(), Some(39));
        press(&mut s, &[Key::Home]);
        assert_eq!(s.cursor_candidate(), Some(0), "back to the first candidate");
    }

    #[test]
    fn the_paging_keys_are_ignored_in_insert_mode() {
        // INS is a one-line field; a paging key has no meaning in it.
        let mut s = session();
        press(&mut s, &[Key::Char('i')]);
        press(&mut s, &[Key::PageDown, Key::End]);
        assert_eq!(
            s.cursor_candidate(),
            None,
            "the cursor stayed on the all-toggle"
        );
        assert_eq!(s.mode(), Mode::Insert);
    }
}
