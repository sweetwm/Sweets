use super::*;
use crate::{
    desktop::{DesktopState, OutputDescriptor, ViewId},
    notify::tabs::TabRasterResult,
};

fn request() -> TabRasterRequest {
    let mut desktop = DesktopState::default();
    desktop.sync_outputs(vec![OutputDescriptor::new(
        crate::desktop::OutputIdentity::new("test", "test", "test", "test"),
        "test".into(),
        LayoutRect::new((0, 0), (100, 100)),
    )]);
    let view = desktop.create_view(false).expect("workspace");
    desktop.map_view(view);
    desktop.group_toggle();
    let group = desktop.tab_bar(view).expect("bar").group;
    TabRasterRequest {
        id: TabRasterId {
            group,
            member: ViewId::for_test(0),
            output: "test".into(),
        },
        key: TabRasterKey {
            title: Some(TabTitle {
                text: "old".into(),
                font: "Sans 10".into(),
                color: sweets_config::TabsConfig::default().text()[0],
                align: sweets_config::TabAlign::Left,
            }),
            width: 1,
            height: 1,
            scale: 1,
            output_scale: 1f64.to_bits(),
            icon_revision: None,
            theme: None,
            theme_revision: 0,
            lookup: None,
        },
        icon: None,
    }
}

#[test]
fn stale_and_failed_rasters_keep_the_installed_pixels_and_do_not_rearm() {
    let request = request();
    let id = request.id.clone();
    let first = request.key.clone();
    let mut cache = TabTextCache::default();
    cache.entries.insert(
        id.clone(),
        Entry {
            desired: request,
            installed: None,
            buffer: None,
            upload: Rc::default(),
        },
    );
    let result = |key, pixels| TabsResult {
        revision: 1,
        labels: vec![TabRasterResult {
            id: id.clone(),
            key,
            pixels,
        }],
    };
    assert!(cache.apply(result(first.clone(), Some(vec![255; 4]))));
    let entry = cache.entries.get_mut(&id).expect("entry");
    entry.desired.key.title = None;
    let second = entry.desired.key.clone();
    assert!(!cache.apply(result(first.clone(), Some(vec![0; 4]))));
    assert_eq!(cache.entries[&id].installed.as_ref(), Some(&first));
    assert!(!cache.apply(result(second, None)));
    assert!(cache.entries[&id].buffer.is_some());
    assert!(!cache.dirty);
}
