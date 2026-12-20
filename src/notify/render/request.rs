use tracing::warn;

use crate::notify::{
    icons::IconResolver,
    worker::{
        BindingsResult, ConfigErrorBarResult, ModeIndicatorResult, NotifyRequest, NotifyResult,
        OutputRaster, RenderedOverlay, SwitcherResult,
    },
};

impl NotifyRequest {
    pub(in crate::notify) fn render(self, icons: &mut IconResolver) -> NotifyResult {
        match self {
            Self::OverviewHints(request) => {
                NotifyResult::OverviewHints(crate::notify::hints::render(request))
            }
            Self::Overview(request) => {
                NotifyResult::Overview(crate::notify::overview::render(request))
            }
            Self::Tabs(mut request) => {
                for label in &mut request.labels {
                    icons.set_theme(label.key.theme.as_deref(), label.key.theme_revision);
                    if label.icon.is_none()
                        && let Some(lookup) = &label.key.lookup
                    {
                        label.icon = icons.resolve(
                            lookup,
                            label.key.theme.as_deref(),
                            label.key.icon_edge(),
                            label.key.scale,
                        );
                    }
                }
                NotifyResult::Tabs(super::render_tabs(request))
            }
            Self::ConfigError(request) => NotifyResult::ConfigError(ConfigErrorBarResult {
                revision: request.revision,
                bars: render_each(
                    request.revision,
                    request.outputs,
                    |output| &output.name,
                    |output| super::render_bar(&request.content, &request.style, output),
                ),
            }),
            Self::ModeIndicator(request) => NotifyResult::ModeIndicator(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(
                    request.revision,
                    request.outputs,
                    |output| &output.output.name,
                    |output| super::render_indicator(&request.content, &request.style, output),
                ),
            }),
            Self::QuitNotice(request) => NotifyResult::QuitNotice(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(
                    request.revision,
                    request.outputs,
                    |output| &output.output.name,
                    |output| super::render_quit_notice(&request.content, &request.style, output),
                ),
            }),
            Self::LockNotice(request) => NotifyResult::LockNotice(ModeIndicatorResult {
                revision: request.revision,
                indicators: render_each(
                    request.revision,
                    request.outputs,
                    |output| &output.output.name,
                    |output| super::render_quit_notice(&request.content, &request.style, output),
                ),
            }),
            Self::Switcher(mut request) => {
                icons.set_theme(
                    request.content.theme.as_deref(),
                    request.content.theme_revision,
                );
                let scale = request
                    .output
                    .scale
                    .ceil()
                    .clamp(1.0, f64::from(super::switcher::MAX_RASTER_SCALE))
                    as i32;
                for row in &mut request.content.rows {
                    if row.icon.is_none() {
                        row.icon = icons.resolve(
                            &row.lookup,
                            request.content.theme.as_deref(),
                            request.style.icon_size(),
                            scale,
                        );
                    }
                }
                match super::render_switcher(&request.content, &request.style, request.output) {
                    Ok((panel, preview)) => NotifyResult::Switcher(SwitcherResult {
                        revision: request.revision,
                        panel: Some(panel),
                        preview,
                    }),
                    Err(error) => {
                        warn!(revision = request.revision, %error, "could not render the switcher");
                        NotifyResult::Switcher(SwitcherResult {
                            revision: request.revision,
                            panel: None,
                            preview: None,
                        })
                    }
                }
            }
            Self::Bindings(request) => NotifyResult::Bindings(BindingsResult {
                revision: request.revision,
                panel: match super::render_bindings(
                    &request.content,
                    &request.style,
                    request.output,
                ) {
                    Ok(panel) => Some(panel),
                    Err(error) => {
                        warn!(revision = request.revision, %error, "could not render the bindings overlay");
                        None
                    }
                },
            }),
        }
    }
}

fn render_each<S>(
    revision: u64,
    outputs: Vec<S>,
    output_name: impl Fn(&S) -> &str,
    mut render: impl FnMut(S) -> Result<RenderedOverlay, String>,
) -> Vec<OutputRaster> {
    outputs
        .into_iter()
        .map(|output| {
            let name = output_name(&output).to_owned();
            match render(output) {
                Ok(overlay) => OutputRaster::Rendered(overlay),
                Err(error) => {
                    warn!(revision, output = name, %error, "could not render a notification overlay for an output");
                    OutputRaster::Failed(name)
                }
            }
        })
        .collect()
}
