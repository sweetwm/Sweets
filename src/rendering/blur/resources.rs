use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            ContextId, Offscreen, Renderer, Texture,
            gles::{GlesError, GlesRenderer, GlesTexture, ffi},
        },
    },
    utils::{Buffer, Physical, Rectangle, Size, Transform},
};

/// two ping-pong textures and the one-texel target whose framebuffer draws into them in turn
#[derive(Debug)]
pub(super) struct BlurTextures {
    pub(super) images: [GlesTexture; 2],
    pub(super) target: GlesTexture,
}

impl BlurTextures {
    pub(super) fn new(
        renderer: &mut GlesRenderer,
        size: Size<i32, Buffer>,
    ) -> Result<Self, GlesError> {
        let primary = renderer.create_buffer(Fourcc::Abgr8888, size)?;
        let scratch = renderer.create_buffer(Fourcc::Abgr8888, size)?;
        configure_clamp(renderer, &[&primary, &scratch])?;
        Ok(Self {
            images: [primary, scratch],
            target: renderer.create_buffer(Fourcc::Abgr8888, Size::from((1, 1)))?,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct BlurResources {
    context: Option<ContextId<GlesTexture>>,
    size: Size<i32, Buffer>,
    textures: Option<BlurTextures>,
    ready: bool,
    failure: Option<FailureKey>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FailureKey {
    context: ContextId<GlesTexture>,
    size: Size<i32, Buffer>,
    commit: smithay::backend::renderer::utils::CommitCounter,
    transform: Transform,
    destination: Rectangle<i32, Physical>,
}

impl BlurResources {
    pub(super) fn prepare(
        &mut self,
        renderer: &mut GlesRenderer,
        size: Size<i32, Buffer>,
    ) -> Result<(), GlesError> {
        let context = renderer.context_id();
        let reusable = self.context.as_ref() == Some(&context)
            && self.size == size
            && self.textures.as_ref().is_some_and(|textures| {
                textures.images.iter().all(|texture| texture.size() == size)
            });
        if reusable {
            return Ok(());
        }
        let textures = BlurTextures::new(renderer, size)?;
        self.context = Some(context);
        self.size = size;
        self.textures = Some(textures);
        self.ready = false;
        self.failure = None;
        Ok(())
    }

    pub(super) fn textures_mut(&mut self) -> Option<&mut BlurTextures> {
        self.textures.as_mut()
    }

    pub(super) fn texture(&self) -> Option<&GlesTexture> {
        self.ready
            .then(|| self.textures.as_ref().map(|textures| &textures.images[0]))
            .flatten()
    }

    pub(super) fn skip_failed(
        &self,
        context: &ContextId<GlesTexture>,
        size: Size<i32, Buffer>,
        commit: smithay::backend::renderer::utils::CommitCounter,
        transform: Transform,
        destination: Rectangle<i32, Physical>,
    ) -> bool {
        self.failure.as_ref().is_some_and(|failure| {
            &failure.context == context
                && failure.size == size
                && failure.commit == commit
                && failure.transform == transform
                && failure.destination == destination
        })
    }

    pub(super) fn mark_ready(&mut self) {
        self.ready = true;
        self.failure = None;
    }

    pub(super) fn mark_failed(
        &mut self,
        context: ContextId<GlesTexture>,
        size: Size<i32, Buffer>,
        commit: smithay::backend::renderer::utils::CommitCounter,
        transform: Transform,
        destination: Rectangle<i32, Physical>,
    ) -> bool {
        let failure = FailureKey {
            context,
            size,
            commit,
            transform,
            destination,
        };
        let first = self.failure.as_ref() != Some(&failure);
        self.ready = false;
        self.failure = Some(failure);
        first
    }
}

pub(super) fn configure_clamp(
    renderer: &mut GlesRenderer,
    textures: &[&GlesTexture],
) -> Result<(), GlesError> {
    renderer.with_context(|gl| {
        for texture in textures {
            // sAFETY: every name comes from this current renderer context and
            // remains alive for the duration of the calls.
            #[expect(
                unsafe_code,
                reason = "the GL texture-parameter calls are FFI; the invariant is stated above"
            )]
            unsafe {
                gl.BindTexture(ffi::TEXTURE_2D, texture.tex_id());
                gl.TexParameteri(
                    ffi::TEXTURE_2D,
                    ffi::TEXTURE_WRAP_S,
                    ffi::CLAMP_TO_EDGE as i32,
                );
                gl.TexParameteri(
                    ffi::TEXTURE_2D,
                    ffi::TEXTURE_WRAP_T,
                    ffi::CLAMP_TO_EDGE as i32,
                );
                // raw auxiliary bindings do not pass through Smithay's normal
                // texture draw path, so establish a non-mipmapped filter here
                // to keep the texture complete on every GLES implementation.
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
            }
        }
    })
}
