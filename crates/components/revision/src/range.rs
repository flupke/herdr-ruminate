use std::ops::RangeInclusive;

use review_repository::repository::{CommitRange, RangeRefusal, RevisionHistoryLine};

#[derive(Default)]
pub(super) struct RangeMarks {
    ends: Vec<usize>,
    pressed: Option<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RowMark {
    End,
    Between,
}

pub(super) enum Marked {
    Nothing,
    One(usize),
    Range(Vec<usize>),
    Refused(RangeRefusal),
}

impl RangeMarks {
    pub(super) fn toggle(&mut self, row: usize) {
        if let Some(index) = self.ends.iter().position(|end| *end == row) {
            self.ends.remove(index);
            return;
        }
        if self.ends.len() == 2 {
            self.ends.clear();
        }
        self.ends.push(row);
    }

    pub(super) fn press(&mut self, row: usize) {
        self.ends.clear();
        self.pressed = Some(row);
    }

    pub(super) fn drag(&mut self, row: usize) -> bool {
        let Some(pressed) = self.pressed else {
            return false;
        };
        self.ends = if pressed == row {
            Vec::new()
        } else {
            vec![pressed, row]
        };
        true
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.pressed.is_some()
    }

    pub(super) fn release(&mut self) {
        self.pressed = None;
    }

    pub(super) fn marked(&self, lines: &[RevisionHistoryLine]) -> Marked {
        match self.ends[..] {
            [] => Marked::Nothing,
            [end] => Marked::One(end),
            [one, other, ..] => line_between(lines, one.min(other)..=one.max(other))
                .map_or_else(Marked::Refused, Marked::Range),
        }
    }

    pub(super) fn mark_of(&self, row: usize, marked: &Marked) -> Option<RowMark> {
        if self.ends.contains(&row) {
            return Some(RowMark::End);
        }
        matches!(marked, Marked::Range(rows) if rows.contains(&row)).then_some(RowMark::Between)
    }
}

pub(super) fn commit_range(lines: &[RevisionHistoryLine], rows: &[usize]) -> Option<CommitRange> {
    let change = |row: Option<&usize>| lines.get(*row?)?.change_id.clone();
    Some(CommitRange {
        first: change(rows.last())?,
        last: change(rows.first())?,
    })
}

/// jj lists a commit above its parents, so the first row holds the newest one.
fn line_between(
    lines: &[RevisionHistoryLine],
    ends: RangeInclusive<usize>,
) -> Result<Vec<usize>, RangeRefusal> {
    let mut row = *ends.start();
    let mut rows = Vec::new();
    loop {
        rows.push(row);
        let parent = match lines[row].parents.as_slice() {
            [parent] => parent,
            [] => return Err(RangeRefusal::SeveralLines),
            _ => return Err(RangeRefusal::Merge),
        };
        if row == *ends.end() {
            return Ok(rows);
        }
        row = lines[..=*ends.end()]
            .iter()
            .position(|line| line.commit_id.as_ref() == Some(parent))
            .ok_or(RangeRefusal::SeveralLines)?;
    }
}

#[cfg(test)]
#[path = "range.tests.rs"]
mod tests;
