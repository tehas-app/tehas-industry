//! Samples the tests share.

use managers::Manager;
use messages::FactoryName;

pub fn factory(name: &str) -> FactoryName {
    FactoryName::new(name)
}

pub fn project(name: &str) -> Manager {
    Manager::Project(factory(name))
}
