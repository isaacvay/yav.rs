//! Deterministic Flow Verification & Counterexample Shrinking (`yav_server::verify`).
//!
//! Lets applications verify state-machine invariants across HTTP/auth/CSRF/checkout
//! or background job workflows without flaky timing:
//! - [`explore_bounded`]: BFS state-space exploration returning the **shortest**
//!   action sequence violating an invariant (or [`Verdict::Proved`]).
//! - [`check_random_sequences`]: deterministic seeded property runner with
//!   automatic prefix/delta shrinking to minimize failing action sequences.

use std::collections::{HashSet, VecDeque};
use std::hash::Hash;

/// Outcome of a bounded state-space exploration or seeded sequence check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict<S, A> {
    /// No invariant violation was found within the configured exploration bound.
    Proved {
        explored_states: usize,
        explored_transitions: usize,
    },
    /// The exploration bound was reached before exhausting all reachable states.
    BoundedOk {
        explored_states: usize,
        explored_transitions: usize,
    },
    /// An invariant failed; `counterexample` holds a shortest (BFS) or shrunk sequence.
    Violated {
        invariant: String,
        counterexample: Vec<A>,
        final_state: S,
        explored_states: usize,
    },
}

/// Complete report emitted by [`explore_bounded`] or [`check_random_sequences`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport<S, A> {
    pub model_name: String,
    pub verdict: Verdict<S, A>,
}

impl<S, A> VerificationReport<S, A> {
    /// Returns `true` when no invariant violation was discovered.
    #[must_use]
    pub fn passed(&self) -> bool {
        !matches!(self.verdict, Verdict::Violated { .. })
    }
}

/// Bounds controlling BFS state-space exploration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExploreConfig {
    pub max_states: usize,
    pub max_depth: usize,
}

impl Default for ExploreConfig {
    fn default() -> Self {
        Self {
            max_states: 10_000,
            max_depth: 16,
        }
    }
}

/// State-machine specification representing a web flow or domain invariant.
pub trait FlowModel {
    type State: Clone + Eq + Hash;
    type Action: Clone;

    /// Human-readable name shown in reports.
    fn name(&self) -> &str;

    /// Initial starting state before any action executes.
    fn initial_state(&self) -> Self::State;

    /// Legal actions available from `state`.
    fn actions(&self, state: &Self::State) -> Vec<Self::Action>;

    /// Deterministic state transition.
    fn apply(&self, state: &Self::State, action: &Self::Action) -> Self::State;

    /// Return `Some(invariant_name)` if `state` violates a safety invariant.
    fn check_invariant(&self, state: &Self::State) -> Option<String>;
}

/// Explore reachable states via BFS up to `config`, guaranteeing the shortest
/// counterexample path whenever an invariant fails.
#[must_use]
pub fn explore_bounded<M: FlowModel>(
    model: &M,
    config: ExploreConfig,
) -> VerificationReport<M::State, M::Action> {
    let model_name = model.name().to_string();
    let initial = model.initial_state();
    if let Some(inv) = model.check_invariant(&initial) {
        return VerificationReport {
            model_name,
            verdict: Verdict::Violated {
                invariant: inv,
                counterexample: Vec::new(),
                final_state: initial,
                explored_states: 1,
            },
        };
    }

    let mut visited: HashSet<M::State> = HashSet::new();
    visited.insert(initial.clone());
    let mut queue: VecDeque<(M::State, Vec<M::Action>)> = VecDeque::new();
    queue.push_back((initial, Vec::new()));
    let mut transitions = 0usize;
    let mut truncated = false;

    while let Some((state, path)) = queue.pop_front() {
        if path.len() >= config.max_depth {
            truncated = true;
            continue;
        }
        for action in model.actions(&state) {
            transitions = transitions.saturating_add(1);
            let next = model.apply(&state, &action);
            if let Some(inv) = model.check_invariant(&next) {
                let mut counterexample = path;
                counterexample.push(action);
                return VerificationReport {
                    model_name,
                    verdict: Verdict::Violated {
                        invariant: inv,
                        counterexample,
                        final_state: next,
                        explored_states: visited.len(),
                    },
                };
            }
            if visited.contains(&next) {
                continue;
            }
            if visited.len() >= config.max_states {
                truncated = true;
                continue;
            }
            let mut next_path = path.clone();
            next_path.push(action);
            visited.insert(next.clone());
            queue.push_back((next, next_path));
        }
    }

    let verdict = if truncated {
        Verdict::BoundedOk {
            explored_states: visited.len(),
            explored_transitions: transitions,
        }
    } else {
        Verdict::Proved {
            explored_states: visited.len(),
            explored_transitions: transitions,
        }
    };
    VerificationReport {
        model_name,
        verdict,
    }
}

fn replay_sequence<M: FlowModel>(model: &M, seq: &[M::Action]) -> Option<(String, M::State)> {
    let mut state = model.initial_state();
    if let Some(inv) = model.check_invariant(&state) {
        return Some((inv, state));
    }
    for action in seq {
        state = model.apply(&state, action);
        if let Some(inv) = model.check_invariant(&state) {
            return Some((inv, state));
        }
    }
    None
}

/// Shrink a failing action sequence by trimming prefixes/elements greedily until
/// no single deletion still reproduces an invariant violation.
#[must_use]
pub fn shrink_sequence<M: FlowModel>(model: &M, mut failing: Vec<M::Action>) -> Vec<M::Action> {
    let mut changed = true;
    while changed && !failing.is_empty() {
        changed = false;
        // First try truncating from the back (keeps shortest prefix).
        for len in 0..failing.len() {
            if replay_sequence(model, &failing[..len]).is_some() {
                failing.truncate(len);
                changed = true;
                break;
            }
        }
        if changed {
            continue;
        }
        // Then try removing individual redundant actions.
        for idx in 0..failing.len() {
            let mut candidate = failing.clone();
            candidate.remove(idx);
            if replay_sequence(model, &candidate).is_some() {
                failing = candidate;
                changed = true;
                break;
            }
        }
    }
    failing
}

/// Run deterministic seeded random action sequences against `model` and shrink
/// the first failing trace into a minimal reproducer.
#[must_use]
pub fn check_random_sequences<M: FlowModel>(
    model: &M,
    seed: u64,
    iterations: usize,
    max_steps: usize,
) -> VerificationReport<M::State, M::Action> {
    let mut rng = crate::sim::SimRng::new(seed);
    let mut transitions = 0usize;
    let model_name = model.name().to_string();

    for _ in 0..iterations {
        let mut state = model.initial_state();
        let mut path = Vec::with_capacity(max_steps);
        if let Some(inv) = model.check_invariant(&state) {
            return VerificationReport {
                model_name,
                verdict: Verdict::Violated {
                    invariant: inv,
                    counterexample: Vec::new(),
                    final_state: state,
                    explored_states: transitions + 1,
                },
            };
        }
        for _ in 0..max_steps {
            let choices = model.actions(&state);
            if choices.is_empty() {
                break;
            }
            let idx = rng.next_usize(choices.len());
            let action = choices[idx].clone();
            state = model.apply(&state, &action);
            path.push(action);
            transitions = transitions.saturating_add(1);
            if model.check_invariant(&state).is_some() {
                let minimal = shrink_sequence(model, path);
                let (inv, final_state) = replay_sequence(model, &minimal)
                    .unwrap_or_else(|| ("unknown".to_string(), state));
                return VerificationReport {
                    model_name,
                    verdict: Verdict::Violated {
                        invariant: inv,
                        counterexample: minimal,
                        final_state,
                        explored_states: transitions,
                    },
                };
            }
        }
    }

    VerificationReport {
        model_name,
        verdict: Verdict::BoundedOk {
            explored_states: iterations,
            explored_transitions: transitions,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct AuthCheckoutState {
        logged_in: bool,
        csrf_valid: bool,
        charged_count: u8,
        order_placed: bool,
        unauthorized_order: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum AuthAction {
        Login,
        Logout,
        RefreshCsrf,
        SubmitOrder { with_csrf: bool },
    }

    struct CheckoutFlow {
        enforce_csrf: bool,
    }

    impl FlowModel for CheckoutFlow {
        type State = AuthCheckoutState;
        type Action = AuthAction;

        fn name(&self) -> &str {
            "auth_csrf_checkout"
        }

        fn initial_state(&self) -> Self::State {
            AuthCheckoutState {
                logged_in: false,
                csrf_valid: false,
                charged_count: 0,
                order_placed: false,
                unauthorized_order: false,
            }
        }

        fn actions(&self, _state: &Self::State) -> Vec<Self::Action> {
            vec![
                AuthAction::Login,
                AuthAction::Logout,
                AuthAction::RefreshCsrf,
                AuthAction::SubmitOrder { with_csrf: false },
                AuthAction::SubmitOrder { with_csrf: true },
            ]
        }

        fn apply(&self, state: &Self::State, action: &Self::Action) -> Self::State {
            let mut next = state.clone();
            match action {
                AuthAction::Login => next.logged_in = true,
                AuthAction::Logout => {
                    next.logged_in = false;
                    next.csrf_valid = false;
                }
                AuthAction::RefreshCsrf => {
                    if next.logged_in {
                        next.csrf_valid = true;
                    }
                }
                AuthAction::SubmitOrder { with_csrf } => {
                    let allowed = if self.enforce_csrf {
                        next.logged_in && next.csrf_valid && *with_csrf
                    } else {
                        next.logged_in
                    };
                    if allowed && !next.order_placed {
                        next.order_placed = true;
                        next.charged_count = next.charged_count.saturating_add(1);
                        if !*with_csrf {
                            next.unauthorized_order = true;
                        }
                    }
                }
            }
            next
        }

        fn check_invariant(&self, state: &Self::State) -> Option<String> {
            if state.unauthorized_order {
                Some("order_submitted_without_valid_csrf".to_string())
            } else if state.charged_count > 1 {
                Some("double_charge".to_string())
            } else {
                None
            }
        }
    }

    #[test]
    fn explore_bounded_finds_shortest_csrf_violation_and_proves_fix() {
        let buggy = CheckoutFlow {
            enforce_csrf: false,
        };
        let report = explore_bounded(&buggy, ExploreConfig::default());
        match report.verdict {
            Verdict::Violated {
                invariant,
                counterexample,
                ..
            } => {
                assert_eq!(invariant, "order_submitted_without_valid_csrf");
                assert_eq!(
                    counterexample,
                    vec![
                        AuthAction::Login,
                        AuthAction::SubmitOrder { with_csrf: false }
                    ]
                );
            }
            other => panic!("expected violation, got {other:?}"),
        }

        let fixed = CheckoutFlow { enforce_csrf: true };
        let ok_report = explore_bounded(&fixed, ExploreConfig::default());
        assert!(ok_report.passed());
        assert!(matches!(ok_report.verdict, Verdict::Proved { .. }));
    }

    #[test]
    fn random_sequence_checker_shrinks_counterexample() {
        let buggy = CheckoutFlow {
            enforce_csrf: false,
        };
        let report = check_random_sequences(&buggy, 42, 200, 12);
        match report.verdict {
            Verdict::Violated { counterexample, .. } => {
                assert_eq!(counterexample.len(), 2);
                assert_eq!(counterexample[0], AuthAction::Login);
                assert_eq!(
                    counterexample[1],
                    AuthAction::SubmitOrder { with_csrf: false }
                );
            }
            other => panic!("expected shrunk violation, got {other:?}"),
        }
    }
}
