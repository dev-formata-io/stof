//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

//! Packages built into the crate.

/// The AI package (official/ai) compiled to bstf and compressed (bstz): `stof run project.stof -a ai` writes it
/// (official/ai/ai.bstf) from the package's source. `import '@formata/ai'` and `Graph::load_ai` parse it.
pub const AI_BSTF: &[u8] = include_bytes!("../../official/ai/ai.bstf");
