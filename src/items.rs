use crate::render::PlotItemContext;
use crate::{ColorScale, PlotBounds, PlotPoint, PlotPoints, PlotValues};
use egui::{Color32, Id};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
/// Screen-space marker outline.
pub enum MarkerShape {
    #[default]
    /// Antialiased filled circle (default).
    Circle,
    /// Filled axis-aligned square.
    Square,
    /// Filled diamond.
    Diamond,
    /// Two diagonal strokes.
    Cross,
}

/// Implement to add custom items. Submit geometry through the context so it
/// participates in the same depth ordering and picking as built-in items.
pub trait PlotItem {
    /// Displayed legend/hover name. Empty names omit the legend entry.
    fn name(&self) -> &str;
    /// Stable item ID; defaults to `Id::unique(self.name())`.
    fn id(&self) -> Id {
        Id::unique(self.name())
    }
    /// Fixed item color, or `None` to use the automatic palette.
    fn color(&self) -> Option<Color32> {
        None
    }
    /// Finite world-space data bounds used for auto-fitting.
    fn bounds(&self) -> PlotBounds;
    /// Submit geometry using the final fitted transform.
    fn render(&self, context: &mut PlotItemContext<'_>);
    /// Whether submitted points and segments can be picked (default true).
    fn allow_hover(&self) -> bool {
        true
    }
}

// Borrow reusable items (including heterogeneous `&dyn PlotItem` layers)
// without copying their coordinates, style columns, or custom state.
impl<T: PlotItem + ?Sized> PlotItem for &T {
    fn name(&self) -> &str {
        (**self).name()
    }
    fn id(&self) -> Id {
        (**self).id()
    }
    fn color(&self) -> Option<Color32> {
        (**self).color()
    }
    fn bounds(&self) -> PlotBounds {
        (**self).bounds()
    }
    fn render(&self, context: &mut PlotItemContext<'_>) {
        (**self).render(context);
    }
    fn allow_hover(&self) -> bool {
        (**self).allow_hover()
    }
}

#[derive(Clone)]
struct Style {
    name: String,
    id: Id,
    color: Option<Color32>,
    highlight: bool,
    hover: bool,
}
impl Style {
    fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: Id::unique(&name),
            name,
            color: None,
            highlight: false,
            hover: true,
        }
    }
    fn scale(&self) -> f32 {
        if self.highlight { 1.5 } else { 1.0 }
    }
}
macro_rules! style_methods {
    () => {
        /// Change the displayed name without changing the stable item ID.
        pub fn name(mut self, name: impl ToString) -> Self {
            self.style.name = name.to_string();
            self
        }
        /// Override the item ID with `Id::unique(id)`. Use distinct stable IDs for series
        /// sharing a displayed name.
        pub fn id(mut self, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
            self.style.id = Id::unique(id);
            self
        }
        /// Set a fixed series color instead of the automatic palette.
        pub fn color(mut self, color: impl Into<Color32>) -> Self {
            self.style.color = Some(color.into());
            self
        }
        /// Enlarge markers or strokes by 1.5x when supported (default false).
        pub fn highlight(mut self, highlight: bool) -> Self {
            self.style.highlight = highlight;
            self
        }
        /// Allow this item to participate in sample picking (default true).
        pub fn allow_hover(mut self, allow: bool) -> Self {
            self.style.hover = allow;
            self
        }
    };
}
macro_rules! trait_style {
    () => {
        fn name(&self) -> &str {
            &self.style.name
        }
        fn id(&self) -> Id {
            self.style.id
        }
        fn color(&self) -> Option<Color32> {
            self.style.color
        }
        fn allow_hover(&self) -> bool {
            self.style.hover
        }
    };
}

/// A filled indexed triangle surface. Vertices can be borrowed, owned, or shared.
///
/// Indices address the supplied vertices. Invalid indices and non-finite faces
/// are skipped; bounds include all supplied vertices. Face colors are optional.
/// Surfaces use average-depth sorting. Picking returns the original face index
/// and barycentric weights for interpolating application-owned attributes.
pub struct Surface<'a> {
    style: Style,
    vertices: PlotPoints<'a>,
    indices: PlotValues<'a, [u32; 3]>,
    colors: PlotValues<'a, Color32>,
    shading: bool,
    vertex_colors: PlotValues<'a, Color32>,
}
impl<'a> Surface<'a> {
    /// Create a surface from vertices and triangle index triplets.
    pub fn new(
        name: impl Into<String>,
        vertices: impl Into<PlotPoints<'a>>,
        indices: impl Into<PlotValues<'a, [u32; 3]>>,
    ) -> Self {
        Self {
            style: Style::new(name),
            vertices: vertices.into(),
            indices: indices.into(),
            colors: PlotValues::default(),
            shading: false,
            vertex_colors: PlotValues::default(),
        }
    }
    style_methods!();
    /// Per-triangle colors in index order. Missing colors use the item's color.
    pub fn colors(mut self, colors: impl Into<PlotValues<'a, Color32>>) -> Self {
        self.colors = colors.into();
        self
    }
    /// Smooth per-vertex colors, interpolated across each triangle. When present,
    /// these override face colors; missing entries use the resolved item color.
    /// Colors are interpolated in screen space by egui's mesh renderer.
    pub fn vertex_colors(mut self, colors: impl Into<PlotValues<'a, Color32>>) -> Self {
        self.vertex_colors = colors.into();
        self
    }
    /// Map a scalar at each vertex, averaging scalars per face before applying
    /// the scale. Colors are computed once and owned by the item.
    pub fn color_by(mut self, mut value: impl FnMut(PlotPoint) -> f64, scale: &ColorScale) -> Self {
        let values: Vec<_> = self
            .vertices
            .as_slice()
            .iter()
            .map(|&p| value(p.into()))
            .collect();
        self.colors = self
            .indices
            .as_slice()
            .iter()
            .map(|f| {
                let sum = f
                    .iter()
                    .try_fold(0.0, |sum, &i| values.get(i as usize).map(|v| sum + v / 3.0));
                scale.color(sum.unwrap_or(f64::NAN))
            })
            .collect::<Vec<_>>()
            .into();
        self
    }
    /// Apply two-sided directional lighting, preserving opacity (default false).
    /// Leave disabled when colors encode a quantitative scale.
    pub fn shading(mut self, enabled: bool) -> Self {
        self.shading = enabled;
        self
    }
}
impl PlotItem for Surface<'_> {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        self.vertices.bounds()
    }
    fn render(&self, context: &mut PlotItemContext<'_>) {
        context.indexed_triangles_colored(
            self.vertices.as_slice(),
            self.indices.as_slice(),
            self.colors.as_slice(),
            self.shading,
            self.vertex_colors.as_slice(),
        );
    }
}

/// A cloud of screen-sized markers.
pub struct Points<'a> {
    style: Style,
    series: PlotPoints<'a>,
    radius: f32,
    shape: MarkerShape,
    colors: PlotValues<'a, Color32>,
    radii: PlotValues<'a, f32>,
    sampling: Option<f32>,
    perspective_scaling: bool,
    radius_limits: [f32; 2],
}
impl<'a> Points<'a> {
    /// Create markers from owned, borrowed, or shared coordinates. The name supplies the initial stable item ID.
    pub fn new(name: impl Into<String>, series: impl Into<PlotPoints<'a>>) -> Self {
        Self {
            style: Style::new(name),
            series: series.into(),
            radius: 3.0,
            shape: MarkerShape::Circle,
            colors: PlotValues::default(),
            radii: PlotValues::default(),
            sampling: None,
            perspective_scaling: false,
            radius_limits: [0.0, 1000.0],
        }
    }
    style_methods!();
    /// Set marker radius in logical pixels (default 3). Clamped to 0..=1000; zero/NaN markers are not drawn.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius.clamp(0.0, 1000.0);
        self
    }
    /// Choose the marker outline; circles are the default.
    pub fn shape(mut self, shape: MarkerShape) -> Self {
        self.shape = shape;
        self
    }
    /// Optional per-point colors; missing entries use the item's color.
    pub fn colors(mut self, colors: impl Into<PlotValues<'a, Color32>>) -> Self {
        self.colors = colors.into();
        self
    }
    /// Per-point radii in logical pixels. Missing entries use `radius`;
    /// nonpositive/non-finite entries suppress their marker.
    pub fn radii(mut self, radii: impl Into<PlotValues<'a, f32>>) -> Self {
        self.radii = radii.into();
        self
    }
    /// Keep the nearest point in each screen cell, reducing mesh size for dense
    /// clouds. Opt-in and approximate: hidden representatives are neither drawn
    /// nor picked. Returned indices still address the original samples.
    /// Cell size is in logical pixels (minimum 1); the grid uses at most 1M cells.
    /// Invalid sizes disable sampling. Full data still determines fitted bounds.
    pub fn screen_space_sampling(mut self, cell_size: f32) -> Self {
        self.sampling = (cell_size.is_finite() && cell_size > 0.0).then_some(cell_size.max(1.0));
        self
    }
    /// Scale marker radii with perspective depth (default false). The configured
    /// radius is the radius at the plot center. Orthographic views are unaffected.
    pub fn perspective_scaling(mut self, enabled: bool) -> Self {
        self.perspective_scaling = enabled;
        self
    }
    /// Clamp visible marker radii after perspective scaling, in logical pixels.
    /// Zero/non-finite input radii remain hidden. Invalid limits are ignored.
    pub fn radius_limits(mut self, limits: std::ops::RangeInclusive<f32>) -> Self {
        let (min, max) = (*limits.start(), *limits.end());
        if min.is_finite() && max.is_finite() && min >= 0.0 && max >= min && max <= 1000.0 {
            self.radius_limits = [min, max];
        }
        self
    }
    /// Color points by a scalar computed from each position. Colors are owned.
    pub fn color_by(mut self, mut value: impl FnMut(PlotPoint) -> f64, scale: &ColorScale) -> Self {
        self.colors = scale
            .colors(self.series.as_slice().iter().map(|&p| value(p.into())))
            .into();
        self
    }
}
impl PlotItem for Points<'_> {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        self.series.bounds()
    }
    fn render(&self, context: &mut PlotItemContext<'_>) {
        if self.sampling.is_some()
            || self.perspective_scaling
            || self.radius_limits != [0.0, 1000.0]
        {
            let fallback = context.color();
            context.point_cloud(
                self.series.as_slice(),
                self.shape,
                self.sampling,
                self.perspective_scaling,
                self.radius_limits,
                |i| {
                    (
                        self.radii.as_slice().get(i).copied().unwrap_or(self.radius)
                            * self.style.scale(),
                        self.colors.as_slice().get(i).copied().unwrap_or(fallback),
                    )
                },
            );
            return;
        }
        context.reserve(self.series.len());
        for (i, &p) in self.series.as_slice().iter().enumerate() {
            let radius = self.radii.as_slice().get(i).copied().unwrap_or(self.radius);
            if !radius.is_finite() {
                continue;
            }
            let color = self
                .colors
                .as_slice()
                .get(i)
                .copied()
                .unwrap_or(context.color());
            context.point(
                p.into(),
                radius.min(1000.0) * self.style.scale(),
                self.shape,
                color,
                i,
            );
        }
    }
}

/// A connected polyline. Non-finite samples break the path.
pub struct Line<'a> {
    style: Style,
    series: PlotPoints<'a>,
    width: f32,
    colors: PlotValues<'a, Color32>,
    widths: PlotValues<'a, f32>,
}
impl<'a> Line<'a> {
    /// Create a polyline from owned, borrowed, or shared coordinates. Non-finite samples break the path.
    pub fn new(name: impl Into<String>, series: impl Into<PlotPoints<'a>>) -> Self {
        Self {
            style: Style::new(name),
            series: series.into(),
            width: 1.5,
            colors: PlotValues::default(),
            widths: PlotValues::default(),
        }
    }
    style_methods!();
    /// Set stroke width in logical pixels (default 1.5). Clamped to 0..=1000; zero/NaN strokes are not drawn.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.clamp(0.0, 1000.0);
        self
    }
    /// Per-segment colors, indexed by the segment's first input vertex.
    /// NaN breaks do not shift these indices. Missing entries use the item color.
    pub fn colors(mut self, colors: impl Into<PlotValues<'a, Color32>>) -> Self {
        self.colors = colors.into();
        self
    }
    /// Per-segment widths, indexed by the first vertex. Missing entries use
    /// `width`; nonpositive/non-finite entries suppress their segment.
    pub fn widths(mut self, widths: impl Into<PlotValues<'a, f32>>) -> Self {
        self.widths = widths.into();
        self
    }
    /// Color segments by the scalar at their first vertex. Colors are owned.
    pub fn color_by(mut self, mut value: impl FnMut(PlotPoint) -> f64, scale: &ColorScale) -> Self {
        self.colors = scale
            .colors(self.series.as_slice().iter().map(|&p| value(p.into())))
            .into();
        self
    }
}
impl PlotItem for Line<'_> {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        self.series.bounds()
    }
    fn render(&self, ctx: &mut PlotItemContext<'_>) {
        if !self.colors.is_empty() || !self.widths.is_empty() {
            let fallback = ctx.color();
            ctx.polyline_styled(self.series.as_slice(), |i| {
                let width = self.widths.as_slice().get(i).copied().unwrap_or(self.width);
                (
                    if width.is_finite() {
                        width.min(1000.0) * self.style.scale()
                    } else {
                        0.0
                    },
                    self.colors.as_slice().get(i).copied().unwrap_or(fallback),
                )
            });
            return;
        }
        ctx.polyline(
            self.series.as_slice(),
            self.width * self.style.scale(),
            ctx.color(),
        );
    }
}

/// Screen-sized arrowheads connecting pairs of world positions.
pub struct Arrows<'a> {
    style: Style,
    origins: PlotPoints<'a>,
    tips: PlotPoints<'a>,
    width: f32,
    tip_length: f32,
}
impl<'a> Arrows<'a> {
    /// Connect corresponding origins and tips. Extra samples in either sequence are not rendered.
    pub fn new(
        name: impl Into<String>,
        origins: impl Into<PlotPoints<'a>>,
        tips: impl Into<PlotPoints<'a>>,
    ) -> Self {
        Self {
            style: Style::new(name),
            origins: origins.into(),
            tips: tips.into(),
            width: 1.5,
            tip_length: 8.0,
        }
    }
    style_methods!();
    /// Set shaft width in logical pixels (default 1.5); zero/NaN widths suppress the arrow.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.clamp(0.0, 1000.0);
        self
    }
    /// Set head length in logical pixels (default 8), capped at 40% of projected shaft length. Zero/NaN suppresses the head.
    pub fn tip_length(mut self, length: f32) -> Self {
        self.tip_length = length.clamp(0.0, 1000.0);
        self
    }
}
impl PlotItem for Arrows<'_> {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        let mut b = PlotBounds::NOTHING;
        for (&origin, &tip) in self.origins.as_slice().iter().zip(self.tips.as_slice()) {
            let origin = PlotPoint::from(origin);
            let tip = PlotPoint::from(tip);
            if origin.is_finite() && tip.is_finite() {
                b.extend_with(origin);
                b.extend_with(tip);
            }
        }
        b
    }
    fn render(&self, ctx: &mut PlotItemContext<'_>) {
        for (i, (&a, &b)) in self
            .origins
            .as_slice()
            .iter()
            .zip(self.tips.as_slice())
            .enumerate()
        {
            ctx.arrow(
                a.into(),
                b.into(),
                self.width * self.style.scale(),
                self.tip_length,
                ctx.color(),
                i,
            );
        }
    }
}

/// A filled convex planar polygon. Use separate triangles for non-convex surfaces.
pub struct Polygon<'a> {
    style: Style,
    series: PlotPoints<'a>,
}
impl<'a> Polygon<'a> {
    /// Fill a convex planar polygon by triangulating its ordered vertices. Fewer than three vertices draw nothing.
    pub fn new(name: impl Into<String>, series: impl Into<PlotPoints<'a>>) -> Self {
        Self {
            style: Style::new(name),
            series: series.into(),
        }
    }
    style_methods!();
}
impl PlotItem for Polygon<'_> {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        self.series.bounds()
    }
    fn render(&self, ctx: &mut PlotItemContext<'_>) {
        let p = self.series.as_slice();
        for i in 1..p.len().saturating_sub(1) {
            ctx.triangle_colored(
                [p[0].into(), p[i].into(), p[i + 1].into()],
                [ctx.color(); 3],
                i - 1,
            );
        }
    }
}

/// A centered text label anchored to a world-space point.
pub struct Text {
    style: Style,
    position: PlotPoint,
    text: String,
}
impl Text {
    /// Place plain text at a world-space position; its name is used for the legend and item ID.
    pub fn new(
        name: impl Into<String>,
        position: impl Into<PlotPoint>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            style: Style::new(name),
            position: position.into(),
            text: text.into(),
        }
    }
    style_methods!();
}
impl PlotItem for Text {
    trait_style!();
    fn bounds(&self) -> PlotBounds {
        let mut b = PlotBounds::NOTHING;
        b.extend_with(self.position);
        b
    }
    fn render(&self, ctx: &mut PlotItemContext<'_>) {
        ctx.text(self.position, self.text.clone(), ctx.color());
    }
}
