use bevy_app::App;
use bevy_ecs::prelude::Entity;

use super::{
    DomAttr, DomClickRequest, DomError, DomPressKeyRequest, DomSelection, DomSnapshot, DomText,
    DomTypeTextRequest,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomClick;

impl TryFrom<(&mut App, Entity, &str)> for DomClick {
    type Error = DomError;

    fn try_from((app, page, selector): (&mut App, Entity, &str)) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        let selection = DomSelection::try_from((snapshot, selector))?;
        if selection.nodes.is_empty() {
            return Err(DomError::ElementNotFound {
                selector: selector.to_string(),
            });
        }
        app.world_mut().write_message(DomClickRequest {
            page,
            selector: selector.to_string(),
        });
        app.update();
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomTypeText;

impl TryFrom<(&mut App, Entity, &str, &str)> for DomTypeText {
    type Error = DomError;

    fn try_from(
        (app, page, selector, text): (&mut App, Entity, &str, &str),
    ) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        let selection = DomSelection::try_from((snapshot, selector))?;
        if selection.nodes.is_empty() {
            return Err(DomError::ElementNotFound {
                selector: selector.to_string(),
            });
        }
        app.world_mut().write_message(DomTypeTextRequest {
            page,
            selector: selector.to_string(),
            text: text.to_string(),
        });
        app.update();
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomPressKey;

impl TryFrom<(&mut App, Entity, &str)> for DomPressKey {
    type Error = DomError;

    fn try_from((app, page, key): (&mut App, Entity, &str)) -> Result<Self, Self::Error> {
        if app.world().get::<DomSnapshot>(page).is_none() {
            return Err(DomError::MissingSnapshot { page });
        }
        app.world_mut().write_message(DomPressKeyRequest {
            page,
            key: key.to_string(),
        });
        app.update();
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomTextAssertion;

impl TryFrom<(&DomSnapshot, &str, &str)> for DomTextAssertion {
    type Error = DomError;

    fn try_from(
        (snapshot, selector, expected): (&DomSnapshot, &str, &str),
    ) -> Result<Self, Self::Error> {
        let actual = DomText::try_from((snapshot, selector))?.0;
        if actual != expected {
            return Err(DomError::TextMismatch {
                selector: selector.to_string(),
                expected: expected.to_string(),
                actual,
            });
        }
        Ok(Self)
    }
}

impl TryFrom<(&App, Entity, &str, &str)> for DomTextAssertion {
    type Error = DomError;

    fn try_from(
        (app, page, selector, expected): (&App, Entity, &str, &str),
    ) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        Self::try_from((snapshot, selector, expected))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomAttrAssertion;

impl TryFrom<(&DomSnapshot, &str, &str, &str)> for DomAttrAssertion {
    type Error = DomError;

    fn try_from(
        (snapshot, selector, attr, expected): (&DomSnapshot, &str, &str, &str),
    ) -> Result<Self, Self::Error> {
        let actual = DomAttr::try_from((snapshot, selector, attr))?.0;
        match actual {
            None => Err(DomError::AttrMissing {
                selector: selector.to_string(),
                attr: attr.to_string(),
            }),
            Some(value) if value != expected => Err(DomError::AttrMismatch {
                selector: selector.to_string(),
                attr: attr.to_string(),
                expected: expected.to_string(),
                actual: value,
            }),
            Some(_) => Ok(Self),
        }
    }
}

impl TryFrom<(&App, Entity, &str, &str, &str)> for DomAttrAssertion {
    type Error = DomError;

    fn try_from(
        (app, page, selector, attr, expected): (&App, Entity, &str, &str, &str),
    ) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        Self::try_from((snapshot, selector, attr, expected))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomExistsAssertion {
    pub count: usize,
}

impl TryFrom<(&DomSnapshot, &str)> for DomExistsAssertion {
    type Error = DomError;

    fn try_from((snapshot, selector): (&DomSnapshot, &str)) -> Result<Self, Self::Error> {
        let selection = DomSelection::try_from((snapshot, selector))?;
        if selection.nodes.is_empty() {
            return Err(DomError::ElementNotFound {
                selector: selector.to_string(),
            });
        }
        Ok(Self {
            count: selection.nodes.len(),
        })
    }
}

impl TryFrom<(&App, Entity, &str)> for DomExistsAssertion {
    type Error = DomError;

    fn try_from((app, page, selector): (&App, Entity, &str)) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        Self::try_from((snapshot, selector))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomMissingAssertion;

impl TryFrom<(&DomSnapshot, &str)> for DomMissingAssertion {
    type Error = DomError;

    fn try_from((snapshot, selector): (&DomSnapshot, &str)) -> Result<Self, Self::Error> {
        let selection = DomSelection::try_from((snapshot, selector))?;
        if !selection.nodes.is_empty() {
            return Err(DomError::UnexpectedElementFound {
                selector: selector.to_string(),
                count: selection.nodes.len(),
            });
        }
        Ok(Self)
    }
}

impl TryFrom<(&App, Entity, &str)> for DomMissingAssertion {
    type Error = DomError;

    fn try_from((app, page, selector): (&App, Entity, &str)) -> Result<Self, Self::Error> {
        let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
            return Err(DomError::MissingSnapshot { page });
        };
        Self::try_from((snapshot, selector))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DomWait {
    pub ticks: usize,
}

impl<F> TryFrom<(&mut App, Entity, usize, F)> for DomWait
where
    F: FnMut(&DomSnapshot) -> bool,
{
    type Error = DomError;

    fn try_from(
        (app, page, max_ticks, mut predicate): (&mut App, Entity, usize, F),
    ) -> Result<Self, Self::Error> {
        if let Some(snapshot) = app.world().get::<DomSnapshot>(page)
            && snapshot.html == snapshot.parsed_html
            && predicate(snapshot)
        {
            return Ok(Self { ticks: 0 });
        }
        for tick in 1..=max_ticks {
            app.update();
            let Some(snapshot) = app.world().get::<DomSnapshot>(page) else {
                return Err(DomError::MissingSnapshot { page });
            };
            if predicate(snapshot) {
                return Ok(Self { ticks: tick });
            }
        }
        if app.world().get::<DomSnapshot>(page).is_none() {
            return Err(DomError::MissingSnapshot { page });
        }
        Err(DomError::WaitTimedOut { page, max_ticks })
    }
}
