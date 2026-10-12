use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// largest shader file a configuration may name, in bytes
pub const ANIMATION_SHADER_MAX_BYTES: u64 = 64 * 1024;

/// a user shader's text and the file it came from, checked for what needs no GPU
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AnimationShader {
    path: PathBuf,
    source: Arc<str>,
}

impl AnimationShader {
    pub(crate) fn from_file(path: PathBuf, bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() as u64 > ANIMATION_SHADER_MAX_BYTES {
            return Err(format!(
                "shader {} exceeds the {ANIMATION_SHADER_MAX_BYTES}-byte limit",
                path.display()
            ));
        }
        let source = String::from_utf8(bytes)
            .map_err(|_| format!("shader {} is not UTF-8 text", path.display()))?;
        for (index, line) in source.lines().enumerate() {
            let line_number = index + 1;
            if line.contains('\0') {
                return Err(format!(
                    "{}:{line_number}: shader contains a NUL byte",
                    path.display()
                ));
            }
            if line.contains("//_DEFINES_") {
                return Err(format!(
                    "{}:{line_number}: `//_DEFINES_` is reserved for the renderer",
                    path.display()
                ));
            }
            let directive = line.trim_start();
            for reserved in ["#version", "#extension"] {
                if directive.starts_with(reserved) {
                    return Err(format!(
                        "{}:{line_number}: remove `{reserved}`; Sweets supplies it",
                        path.display()
                    ));
                }
            }
        }
        Ok(Self {
            path,
            source: Arc::from(source),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn source(&self) -> &Arc<str> {
        &self.source
    }
}

/// the user shader each shader-capable family draws with
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AnimationShaders {
    window_open: Option<AnimationShader>,
    window_close: Option<AnimationShader>,
}

impl AnimationShaders {
    pub const fn window_open(&self) -> Option<&AnimationShader> {
        self.window_open.as_ref()
    }

    pub const fn window_close(&self) -> Option<&AnimationShader> {
        self.window_close.as_ref()
    }

    pub(crate) fn window_open_mut(&mut self) -> &mut Option<AnimationShader> {
        &mut self.window_open
    }

    pub(crate) fn window_close_mut(&mut self) -> &mut Option<AnimationShader> {
        &mut self.window_close
    }
}
