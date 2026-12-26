use super::super::drc::engine::{DrcEngine, RulesError};
use super::super::connectivity::ConnectivityData;
use super::super::board::Board;
use super::{expr_board, FillRules};
use crate::kiid::Kiid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillReport {
    pub refill_converged: bool,
    pub refused: Vec<Kiid>,
    pub rules_error: Option<String>,
}

impl FillReport {
    pub fn done(refill_converged: bool, refused: Vec<Kiid>) -> FillReport {
        FillReport { refill_converged, refused, rules_error: None }
    }

    pub fn rules_refusal(&self, what: &str) -> Option<String> {
        self.rules_error.as_ref().map(|error| format!("{what}, the custom rules do not compile: {error}"))
    }

    pub(super) fn refusing(error: &RulesError) -> FillReport {
        FillReport { refill_converged: true, refused: Vec::new(), rules_error: Some(error.to_string()) }
    }
}

pub(crate) fn validate_rules(board: &Board, rules: &FillRules) -> Result<(), RulesError> {
    let connectivity = ConnectivityData::default();
    let expr = expr_board(board, rules, &connectivity);
    match DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).1 {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
