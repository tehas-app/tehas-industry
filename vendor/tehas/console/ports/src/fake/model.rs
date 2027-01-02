//! `FakeModels`: a `ModelServer` in memory that records what it was asked.

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::state::lock;
use crate::{ModelEndpoint, ModelServer, NoModels};

/// One thing a `FakeModels` was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelAsked {
    /// The models offered at this address.
    Offered(String),
    /// Whether this model at this address reads a picture.
    ReadsImage(String, String),
}

/// A `ModelServer` in memory. An address it was told nothing of is silent,
/// and no model reads a picture.
#[derive(Debug, Default)]
pub struct FakeModels {
    offers: BTreeMap<String, Result<Vec<String>, NoModels>>,
    asked: Mutex<Vec<ModelAsked>>,
}

impl FakeModels {
    /// The address `url` offers `models`.
    pub fn offers(mut self, url: &str, models: &[&str]) -> Self {
        let models = models.iter().map(|m| m.to_string()).collect();
        self.offers.insert(url.to_string(), Ok(models));
        self
    }

    /// The address `url` gives no list, for this reason.
    pub fn fails(mut self, url: &str, why: NoModels) -> Self {
        self.offers.insert(url.to_string(), Err(why));
        self
    }

    /// Everything it was asked, in order.
    pub fn asked(&self) -> Vec<ModelAsked> {
        lock(&self.asked).clone()
    }
}

impl ModelServer for FakeModels {
    fn offered(&self, at: &ModelEndpoint) -> Result<Vec<String>, NoModels> {
        lock(&self.asked).push(ModelAsked::Offered(at.url.clone()));
        self.offers
            .get(&at.url)
            .cloned()
            .unwrap_or(Err(NoModels::Silent))
    }

    fn reads_image(&self, at: &ModelEndpoint, model: &str) -> bool {
        lock(&self.asked).push(ModelAsked::ReadsImage(at.url.clone(), model.to_string()));
        false
    }
}
