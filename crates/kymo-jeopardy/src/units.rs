//! Progress counted in units: what "solved over total" means everywhere a total appears.
//!
//! A unit is one thing a participant can get right. A single flag challenge is one unit, a
//! multi flag challenge one per flag, a DFIR challenge one per question, and a coding or
//! Responder challenge one (the program that passes, the flag the Verifier holds). Totals add
//! up the units of the challenges players can see; done counts never go above them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What a challenge is made of, for counting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "count")]
pub enum Shape {
    /// One flag: a plain flag, a coding challenge or a Responder.
    Single,
    /// A multi flag challenge with this many flags.
    Flags(u32),
    /// A DFIR challenge with this many questions.
    Questions(u32),
}

impl Shape {
    /// How many units the challenge has.
    pub fn units(self) -> u32 {
        match self {
            Shape::Single => 1,
            Shape::Flags(n) | Shape::Questions(n) => n,
        }
    }
}

/// Units done out of a total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Units {
    pub done: u32,
    pub total: u32,
}

/// The units of one challenge, given how many of its units a participant has. More found
/// units than the challenge has (a flag or question removed later) count as all of them.
pub fn of_challenge(shape: Shape, found: u32) -> Units {
    let total = shape.units();
    Units {
        done: found.min(total),
        total,
    }
}

/// Units done and total over the counted challenges. `shapes` holds only the challenges
/// players can see; anything in `found` that is not there (hidden, unreleased) is ignored.
pub fn count(shapes: &BTreeMap<u64, Shape>, found: &BTreeMap<u64, u32>) -> Units {
    shapes.iter().fold(Units::default(), |acc, (id, shape)| {
        let one = of_challenge(*shape, found.get(id).copied().unwrap_or(0));
        Units {
            done: acc.done.saturating_add(one.done),
            total: acc.total.saturating_add(one.total),
        }
    })
}

/// What the units are called on a board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    Flags,
    Answers,
}

/// "Answers" once any counted challenge asks questions, "Flags" otherwise.
pub fn label<'a>(shapes: impl IntoIterator<Item = &'a Shape>) -> Label {
    if shapes.into_iter().any(|s| matches!(s, Shape::Questions(_))) {
        Label::Answers
    } else {
        Label::Flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shapes(list: &[(u64, Shape)]) -> BTreeMap<u64, Shape> {
        list.iter().copied().collect()
    }

    #[test]
    fn each_kind_has_its_units() {
        assert_eq!(Shape::Single.units(), 1);
        assert_eq!(Shape::Flags(2).units(), 2);
        assert_eq!(Shape::Questions(10).units(), 10);
    }

    #[test]
    fn two_flags_and_ten_answers_make_twelve() {
        let s = shapes(&[(1, Shape::Flags(2)), (2, Shape::Questions(10))]);
        let none = count(&s, &BTreeMap::new());
        assert_eq!(none, Units { done: 0, total: 12 });
        let some = count(&s, &BTreeMap::from([(1, 1), (2, 6)]));
        assert_eq!(some, Units { done: 7, total: 12 });
        let all = count(&s, &BTreeMap::from([(1, 2), (2, 10)]));
        assert_eq!(
            all,
            Units {
                done: 12,
                total: 12
            }
        );
    }

    #[test]
    fn partial_dfir_counts_its_answered_questions() {
        let s = shapes(&[(5, Shape::Questions(3))]);
        assert_eq!(
            count(&s, &BTreeMap::from([(5, 2)])),
            Units { done: 2, total: 3 }
        );
    }

    #[test]
    fn hidden_challenges_count_nowhere() {
        let s = shapes(&[(1, Shape::Single)]);
        let found = BTreeMap::from([(1, 1), (99, 4)]);
        assert_eq!(count(&s, &found), Units { done: 1, total: 1 });
    }

    #[test]
    fn done_never_exceeds_total() {
        let kinds = [
            Shape::Single,
            Shape::Flags(0),
            Shape::Flags(1),
            Shape::Flags(3),
            Shape::Questions(0),
            Shape::Questions(4),
            Shape::Questions(50),
        ];
        for (i, a) in kinds.iter().enumerate() {
            for b in &kinds {
                let s = shapes(&[(1, *a), (2, *b)]);
                for f1 in [0, 1, 2, 5, 60, u32::MAX] {
                    for f2 in [0, 3, 51, u32::MAX] {
                        let found = BTreeMap::from([(1, f1), (2, f2), (3, f1)]);
                        let u = count(&s, &found);
                        assert!(u.done <= u.total, "case {i}: {u:?}");
                        assert_eq!(u.total, a.units() + b.units());
                        assert!(of_challenge(*a, f1).done <= a.units());
                    }
                }
            }
        }
    }

    #[test]
    fn the_label_follows_the_questions() {
        assert_eq!(label(&[Shape::Single, Shape::Flags(2)]), Label::Flags);
        assert_eq!(label(&[Shape::Single, Shape::Questions(2)]), Label::Answers);
        assert_eq!(label(&[]), Label::Flags);
    }
}
