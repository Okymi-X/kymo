//! Progress counted in units, for the scoreboard, the progress pages and the CSV export. The
//! rule itself is `kymo_jeopardy::units`; this module only says which board entries belong to
//! which challenge, and which challenges count right now.

use std::collections::{BTreeMap, BTreeSet};

use kymo_jeopardy::units::{self, Label, Shape, Units};
use kymo_jeopardy::{Solve, team_breakdown};

use crate::challenge_store::ChallengeRow;
use crate::jeopardy_store::Board;
use crate::submit::released;

/// Whether players can see this challenge now: published or retired, and released.
pub fn counts_now(row: &ChallengeRow, now: i64) -> bool {
    row.state != "draft" && released(row, now).is_ok()
}

/// What one participant did on one challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeUnits {
    pub challenge_id: i64,
    pub units: Units,
    /// Points earned so far on it, partial DFIR answers and multi flag shares included.
    pub points: i64,
    pub hints_cost: i64,
    /// The latest unit done.
    pub last_at: i64,
}

/// One participant's units, per challenge, and the points of all their entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Breakdown {
    pub points: i64,
    pub challenges: Vec<ChallengeUnits>,
}

/// Counts a board in units over the challenges that count at one moment.
pub struct Counter<'a> {
    board: &'a Board,
    shapes: BTreeMap<u64, Shape>,
    /// Units found per board participant and counting challenge.
    on_board: BTreeMap<u64, BTreeMap<u64, u32>>,
}

impl<'a> Counter<'a> {
    pub fn new(board: &'a Board, now: i64) -> Self {
        let shapes = board
            .catalog
            .iter()
            .filter(|c| counts_now(c, now))
            .filter_map(|c| {
                let shape = board.shapes.get(&c.id)?;
                Some((u64::try_from(c.id).ok()?, *shape))
            })
            .collect();
        let mut counter = Counter {
            board,
            shapes,
            on_board: BTreeMap::new(),
        };
        counter.on_board = counter.found(&board.solves);
        counter
    }

    /// The units of every challenge that counts.
    pub fn total(&self) -> u32 {
        units::count(&self.shapes, &BTreeMap::new()).total
    }

    pub fn label(&self) -> Label {
        units::label(self.shapes.values())
    }

    /// The counting challenge a board id belongs to, if it is a unit of one.
    fn owner(&self, board_id: u64) -> Option<u64> {
        let owner = u64::try_from(*self.board.unit_owner.get(&board_id)?).ok()?;
        self.shapes.contains_key(&owner).then_some(owner)
    }

    /// Distinct units found per participant and challenge.
    fn found(&self, solves: &[Solve]) -> BTreeMap<u64, BTreeMap<u64, u32>> {
        let mut seen = BTreeSet::new();
        let mut out: BTreeMap<u64, BTreeMap<u64, u32>> = BTreeMap::new();
        for s in solves {
            let Some(owner) = self.owner(s.challenge) else {
                continue;
            };
            if seen.insert((s.participant, s.challenge)) {
                *out.entry(s.participant)
                    .or_default()
                    .entry(owner)
                    .or_default() += 1;
            }
        }
        out
    }

    /// Units done and total for every participant on the board.
    pub fn by_participant(&self) -> BTreeMap<u64, Units> {
        self.board
            .participants
            .iter()
            .map(|p| {
                let mine = self.on_board.get(&p.id).cloned().unwrap_or_default();
                (p.id, units::count(&self.shapes, &mine))
            })
            .collect()
    }

    /// The counting challenges this participant has every unit of.
    pub fn completed(&self, participant: u64) -> Vec<i64> {
        let Some(mine) = self.on_board.get(&participant) else {
            return Vec::new();
        };
        self.shapes
            .iter()
            .filter(|(id, shape)| {
                let u = units::of_challenge(**shape, mine.get(id).copied().unwrap_or(0));
                u.total > 0 && u.done == u.total
            })
            .filter_map(|(id, _)| i64::try_from(*id).ok())
            .collect()
    }

    /// Per challenge units and points for each of `who`, from entries whose `participant` is
    /// one of them (a board participant, or a team member with `Board::member_solves`). Points
    /// are valued exactly as the board values them.
    pub fn breakdown(&self, who: &[u64], solves: &[Solve]) -> BTreeMap<u64, Breakdown> {
        let counts = self.board.counts();
        let found = self.found(solves);
        let hints: BTreeMap<(u64, u64), i64> = solves
            .iter()
            .map(|s| ((s.participant, s.challenge), s.hints_cost))
            .collect();
        team_breakdown(who, &self.board.challenges, solves, &counts)
            .into_iter()
            .map(|member| {
                let mut per: BTreeMap<u64, ChallengeUnits> = BTreeMap::new();
                let mine = found.get(&member.participant);
                for s in &member.solves {
                    let Some(owner) = self.owner(s.challenge) else {
                        continue;
                    };
                    let Some(shape) = self.shapes.get(&owner) else {
                        continue;
                    };
                    let done = mine.and_then(|m| m.get(&owner)).copied().unwrap_or(0);
                    let entry = per.entry(owner).or_insert_with(|| ChallengeUnits {
                        challenge_id: i64::try_from(owner).unwrap_or_default(),
                        units: units::of_challenge(*shape, done),
                        points: 0,
                        hints_cost: 0,
                        last_at: s.at,
                    });
                    entry.points = entry.points.saturating_add(s.points);
                    entry.hints_cost = entry.hints_cost.saturating_add(
                        hints
                            .get(&(member.participant, s.challenge))
                            .copied()
                            .unwrap_or(0),
                    );
                    entry.last_at = entry.last_at.max(s.at);
                }
                let mut challenges: Vec<ChallengeUnits> = per.into_values().collect();
                challenges.sort_by_key(|c| (c.last_at, c.challenge_id));
                (
                    member.participant,
                    Breakdown {
                        points: member.points,
                        challenges,
                    },
                )
            })
            .collect()
    }
}
