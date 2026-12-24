use mlua::Lua;

/// where a declaration was written, kept for checks that run after evaluation
#[derive(Clone, Debug, Default)]
pub(crate) struct Origin {
    pub(crate) layer: usize,
    /// position among all declarations, so a conflict can name the later one
    order: usize,
    pub(crate) source: Option<(String, usize)>,
}

impl Origin {
    /// reads the source line calling into the configuration API right now
    pub(crate) fn capture(lua: &Lua, layer: usize, order: usize) -> Self {
        // level 0 is the API function itself, and only Lua frames have a line
        let source = (1..)
            .map_while(|level| {
                lua.inspect_stack(level, |frame| {
                    let line = frame.current_line()?;
                    Some((frame.source().source?.into_owned(), line))
                })
            })
            .flatten()
            .next();
        Self {
            layer,
            order,
            source,
        }
    }

    pub(crate) fn latest<'a>(origins: impl IntoIterator<Item = &'a Self>) -> Self {
        origins
            .into_iter()
            .max_by_key(|origin| origin.order)
            .cloned()
            .unwrap_or_default()
    }
}
