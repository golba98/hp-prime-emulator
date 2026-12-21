//! The PPL virtual machine: values, execution, built-in commands and the
//! host interface.

mod app_geometry;
mod app_numeric;
mod app_plot;
pub mod builtins;
pub mod cas;
pub mod collections;
pub mod error;
pub mod host;
pub mod machine;
pub mod ops;
pub mod rng;
pub mod session;
pub mod settings;
mod statistics_columns;
pub mod value;

pub use app_geometry::GeometryPlotSettings;
pub use app_numeric::{AppNumericSettings, Graph3dNumericSettings};
pub use app_plot::background::{
    Background as StatisticsPlotBackground, Field as PlotBackgroundField,
    Picture as PlotBackgroundPicture, Placement as PlotBackgroundPlacement,
};
pub use app_plot::{AppPlotSettings, PlotBound, PlotCursorMode};
pub use error::{ErrorKind, ResourceKind, RtResult, RuntimeError, TraceFrame};
pub use host::{
    Dialog, DialogResult, DisplayMode, HeadlessHost, Host, ScriptEvent, ScriptedInput,
    parse_key_script,
};
pub use machine::{DebugAction, Debugger, Limits, Machine, eval_text_with};
pub use session::{PortableValue, SessionContext, SessionRun, SessionSnapshot, SourceIdentity};
pub use settings::{AngleMode, AppSettings, Settings, StringFormatVersion};
pub use value::Value;

pub mod linker;
pub use linker::{LinkedProgram, ModuleSource, link_sources, link_sources_with_base};
