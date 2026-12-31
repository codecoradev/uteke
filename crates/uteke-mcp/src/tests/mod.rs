//! Tests of the tools through the handler, one file per subject.

use crate::fence::*;
use crate::tools::{documents::*, graph::*, memory::*, rooms::*, *};
use crate::*;

mod author;
mod capture;
mod contradiction;
mod doc_similar;
mod error_wire;
mod fence;
mod graph_edge;
mod id_resolution;
mod initialize_instructions;
mod isolation;
mod namespace_deprecation;
mod privacy;
mod read_only_gate;
mod recall_settings;
mod rejected_value;
mod remember_decode;
mod room_list_filter;
mod room_recall;
mod rooms_core;
mod skill_tool;
mod supersession;
