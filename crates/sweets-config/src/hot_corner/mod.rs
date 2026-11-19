use std::{sync::Arc, time::Duration};

use crate::{BindingAction, MonitorSelector};

pub(crate) mod lua;

pub const HOT_CORNER_LIMIT: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
}

impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
    ];

    pub(crate) fn parse(name: &str) -> Option<Self> {
        match name {
            "top-left" => Some(Self::TopLeft),
            "top-right" => Some(Self::TopRight),
            "bottom-right" => Some(Self::BottomRight),
            "bottom-left" => Some(Self::BottomLeft),
            _ => None,
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HotCorner {
    corner: Corner,
    action: BindingAction,
    size: u16,
    monitor: Option<MonitorSelector>,
    fullscreen: bool,
    delay: Duration,
}

impl HotCorner {
    pub const fn corner(&self) -> Corner {
        self.corner
    }

    pub fn action(&self) -> &BindingAction {
        &self.action
    }

    pub const fn size(&self) -> u16 {
        self.size
    }

    pub fn monitor(&self) -> Option<&MonitorSelector> {
        self.monitor.as_ref()
    }

    pub const fn fullscreen(&self) -> bool {
        self.fullscreen
    }

    pub const fn delay(&self) -> Duration {
        self.delay
    }

    pub(crate) fn new(
        corner: Corner,
        action: BindingAction,
        size: u16,
        monitor: Option<MonitorSelector>,
        fullscreen: bool,
        delay: Duration,
    ) -> Self {
        Self {
            corner,
            action,
            size,
            monitor,
            fullscreen,
            delay,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HotCornerConfig {
    declarations: Arc<[HotCorner]>,
}

impl HotCornerConfig {
    pub fn declarations(&self) -> &[HotCorner] {
        &self.declarations
    }

    pub(crate) fn new(declarations: Vec<HotCorner>) -> Self {
        Self {
            declarations: declarations.into(),
        }
    }
}
