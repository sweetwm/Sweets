#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HdrCapability {
    pub(crate) chromaticities: Option<[[f32; 2]; 4]>,
    pub(crate) max_luminance: Option<f32>,
    pub(crate) max_frame_average: Option<f32>,
    pub(crate) min_luminance: Option<f32>,
}

impl HdrCapability {
    pub(crate) fn synthetic() -> Self {
        Self {
            chromaticities: Some([[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]]),
            max_luminance: Some(1000.0),
            max_frame_average: Some(400.0),
            min_luminance: Some(0.05),
        }
    }
}
