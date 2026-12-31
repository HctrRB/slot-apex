//! Single-pass RetroArch `.glsl` shader compiler and renderer.
//!
//! Preprocesses RetroArch shaders so common desktop GLSL 1.20/1.30 idioms (cg2glsl output,
//! `#pragma parameter` defaults, top-level helper functions before `precision`, and
//! `float arr[N] = float[](...)` array initializers) compile cleanly on both OpenGL ES 2.0
//! (Mali-G31, GLSL ES 1.00) and Desktop OpenGL 3.3 Core.

use crate::surface::{GfxError, OUT_H, OUT_W};
use std::ffi::CString;

const VERT_LOC: gl::types::GLuint = 0;
const TEX_LOC: gl::types::GLuint = 1;
const COL_LOC: gl::types::GLuint = 2;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Stage {
    Shared,
    Vertex,
    Fragment,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum ColourCorrection {
    Off,
    Gba,
    Gbc,
    /// Classic Pokefan531 `gba-color-old.glsl` color transform.
    GbaOld,
}

impl ColourCorrection {
    pub fn mode(self) -> f32 {
        match self {
            ColourCorrection::Off => 0.0,
            ColourCorrection::Gba => 1.0,
            ColourCorrection::Gbc => 2.0,
            ColourCorrection::GbaOld => 3.0,
        }
    }
}

/// Preprocessed RetroArch shader ready for GL compilation.
#[derive(Clone, Debug)]
pub struct PreprocessedShader {
    pub vertex: String,
    pub fragment: String,
    pub params: Vec<(String, f32)>,
}

/// Rewrites a RetroArch single-pass `.glsl` source into `(vertex, fragment, params)`.
pub fn preprocess_retroarch_glsl(source: &str, is_es: bool) -> PreprocessedShader {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");

    let mut params: Vec<(String, f32)> = Vec::new();
    let mut cleaned_lines: Vec<String> = Vec::new();
    let mut shared_inits: Vec<String> = Vec::new();
    let mut vert_inits: Vec<String> = Vec::new();
    let mut frag_inits: Vec<String> = Vec::new();

    // Track preprocessor nesting so `#if defined(VERTEX)` / `#elif defined(FRAGMENT)`
    // are distinguished from inner `#if __VERSION__ >= 130` blocks.
    let mut stack: Vec<Option<Stage>> = Vec::new();
    let mut stage = Stage::Shared;

    for raw_line in normalized.lines() {
        let trimmed = raw_line.trim();

        if trimmed.starts_with("#version") {
            cleaned_lines.push(String::new());
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("#pragma parameter ") {
            if let Some((name, val)) = parse_pragma_parameter(rest) {
                if !params.iter().any(|(n, _)| n == &name) {
                    params.push((name, val));
                }
            }
            cleaned_lines.push(String::new());
            continue;
        }

        if let Some(next_stage) = detect_if_stage(trimmed) {
            stack.push(Some(next_stage));
            stage = next_stage;
            cleaned_lines.push(raw_line.to_string());
            continue;
        } else if trimmed.starts_with("#if") {
            stack.push(None);
            cleaned_lines.push(raw_line.to_string());
            continue;
        } else if let Some(next_stage) = detect_elif_stage(trimmed) {
            if let Some(top) = stack.last_mut() {
                if top.is_some() {
                    *top = Some(next_stage);
                    stage = next_stage;
                }
            }
            cleaned_lines.push(raw_line.to_string());
            continue;
        } else if trimmed.starts_with("#endif") {
            stack.pop();
            stage = stack.iter().rev().find_map(|s| *s).unwrap_or(Stage::Shared);
            cleaned_lines.push(raw_line.to_string());
            continue;
        }

        if let Some((decl, assigns)) = rewrite_array_initializer(raw_line) {
            match stage {
                Stage::Shared => shared_inits.extend(assigns),
                Stage::Vertex => vert_inits.extend(assigns),
                Stage::Fragment => frag_inits.extend(assigns),
            }
            cleaned_lines.push(decl);
        } else {
            cleaned_lines.push(raw_line.to_string());
        }
    }

    let mut vert_body = cleaned_lines.join("\n");
    let mut frag_body = vert_body.clone();

    if !shared_inits.is_empty() || !vert_inits.is_empty() {
        let mut all = Vec::with_capacity(shared_inits.len() + vert_inits.len());
        all.extend(shared_inits.iter().cloned());
        all.extend(vert_inits);
        vert_body = inject_into_main(&vert_body, Stage::Vertex, &all);
    }
    if !shared_inits.is_empty() || !frag_inits.is_empty() {
        let mut all = Vec::with_capacity(shared_inits.len() + frag_inits.len());
        all.extend(shared_inits);
        all.extend(frag_inits);
        frag_body = inject_into_main(&frag_body, Stage::Fragment, &all);
    }

    let has_param_uniform = !params.is_empty() && vert_body.contains("PARAMETER_UNIFORM");
    let param_define = if has_param_uniform {
        "#define PARAMETER_UNIFORM\n"
    } else {
        ""
    };

    let (vert_header, frag_header) = if is_es {
        (
            format!("#version 100\n#define VERTEX\n{param_define}"),
            format!(
                "#version 100\n\
                 #ifdef GL_FRAGMENT_PRECISION_HIGH\n\
                 precision highp float;\n\
                 precision highp int;\n\
                 #else\n\
                 precision mediump float;\n\
                 precision mediump int;\n\
                 #endif\n\
                 #define FRAGMENT\n{param_define}"
            ),
        )
    } else {
        (
            format!("#version 330 core\n#define VERTEX\n{param_define}"),
            format!("#version 330 core\n#define FRAGMENT\n{param_define}"),
        )
    };

    PreprocessedShader {
        vertex: format!("{vert_header}{vert_body}\n"),
        fragment: format!("{frag_header}{frag_body}\n"),
        params,
    }
}

fn parse_pragma_parameter(rest: &str) -> Option<(String, f32)> {
    let rest = rest.trim();
    let end_name = rest.find(char::is_whitespace)?;
    let name = &rest[..end_name];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let after_name = rest[end_name..].trim_start();
    let after_desc = if let Some(inner) = after_name.strip_prefix('"') {
        let close = inner.find('"')?;
        inner[close + 1..].trim_start()
    } else {
        after_name
    };
    let default_tok = after_desc.split_whitespace().next()?;
    let val = default_tok.parse::<f32>().ok()?;
    Some((name.to_string(), val))
}

fn detect_if_stage(trimmed: &str) -> Option<Stage> {
    if !trimmed.starts_with("#if") {
        return None;
    }
    if trimmed.contains("defined(VERTEX)") || trimmed.contains("defined VERTEX") {
        Some(Stage::Vertex)
    } else if trimmed.contains("defined(FRAGMENT)") || trimmed.contains("defined FRAGMENT") {
        Some(Stage::Fragment)
    } else {
        None
    }
}

fn detect_elif_stage(trimmed: &str) -> Option<Stage> {
    if !trimmed.starts_with("#elif") {
        return None;
    }
    if trimmed.contains("defined(VERTEX)") || trimmed.contains("defined VERTEX") {
        Some(Stage::Vertex)
    } else if trimmed.contains("defined(FRAGMENT)") || trimmed.contains("defined FRAGMENT") {
        Some(Stage::Fragment)
    } else {
        None
    }
}

/// Rewrites `[const ]<type> <name>[<N>] = <type>[<optN>](<v0>, <v1>, ...);` into
/// `(<type> <name>[<N>];, vec!["<name>[0] = <v0>;", ...])`.
fn rewrite_array_initializer(line: &str) -> Option<(String, Vec<String>)> {
    let trimmed = line.trim();
    if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('#') {
        return None;
    }
    let body = trimmed.strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();

    let lhs_no_const = lhs.strip_prefix("const ").map_or(lhs, str::trim_start);
    let mut parts = lhs_no_const.split_whitespace();
    let ty = parts.next()?;
    let name_and_dim = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    if !matches!(ty, "float" | "int" | "vec2" | "vec3" | "vec4") {
        return None;
    }
    let open_br = name_and_dim.find('[')?;
    let close_br = name_and_dim.find(']')?;
    if close_br <= open_br + 1 || close_br != name_and_dim.len() - 1 {
        return None;
    }
    let name = &name_and_dim[..open_br];
    let dim_str = &name_and_dim[open_br + 1..close_br];
    let dim: usize = dim_str.trim().parse().ok()?;
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.is_empty() {
        return None;
    }

    let rhs_after_ty = rhs.strip_prefix(ty)?.trim_start();
    let rhs_after_br = rhs_after_ty.strip_prefix('[')?;
    let close_rhs_br = rhs_after_br.find(']')?;
    let inner_args = rhs_after_br[close_rhs_br + 1..].trim_start();
    let inner_args = inner_args.strip_prefix('(')?.strip_suffix(')')?;

    let values = split_top_level_commas(inner_args);
    if values.len() != dim {
        return None;
    }

    let indent_len = line.len() - line.trim_start().len();
    let indent = &line[..indent_len];
    let decl = format!("{indent}{ty} {name}[{dim}];");
    let assigns = values
        .into_iter()
        .enumerate()
        .map(|(i, v)| format!("    {name}[{i}] = {};", v.trim()))
        .collect();
    Some((decl, assigns))
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// Inserts `stmts` right after the opening `{` of `void main()` inside `target` stage.
fn inject_into_main(source: &str, target: Stage, stmts: &[String]) -> String {
    let mut out = String::with_capacity(source.len() + stmts.len() * 32);
    let mut stack: Vec<Option<Stage>> = Vec::new();
    let mut stage = Stage::Shared;
    let mut awaiting_brace = false;
    let mut injected = false;

    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(next_stage) = detect_if_stage(trimmed) {
            stack.push(Some(next_stage));
            stage = next_stage;
        } else if trimmed.starts_with("#if") {
            stack.push(None);
        } else if let Some(next_stage) = detect_elif_stage(trimmed) {
            if let Some(top) = stack.last_mut() {
                if top.is_some() {
                    *top = Some(next_stage);
                    stage = next_stage;
                }
            }
        } else if trimmed.starts_with("#endif") {
            stack.pop();
            stage = stack.iter().rev().find_map(|s| *s).unwrap_or(Stage::Shared);
        }

        if !injected && stage == target {
            if !awaiting_brace && is_void_main(trimmed) {
                if let Some(pos) = line.find('{') {
                    out.push_str(&line[..=pos]);
                    out.push('\n');
                    for s in stmts {
                        out.push_str(s);
                        out.push('\n');
                    }
                    out.push_str(&line[pos + 1..]);
                    out.push('\n');
                    injected = true;
                    continue;
                }
                awaiting_brace = true;
            } else if awaiting_brace {
                if let Some(pos) = line.find('{') {
                    out.push_str(&line[..=pos]);
                    out.push('\n');
                    for s in stmts {
                        out.push_str(s);
                        out.push('\n');
                    }
                    out.push_str(&line[pos + 1..]);
                    out.push('\n');
                    injected = true;
                    awaiting_brace = false;
                    continue;
                }
            }
        }

        out.push_str(line);
        out.push('\n');
    }
    out
}

fn is_void_main(trimmed: &str) -> bool {
    if !trimmed.starts_with("void") {
        return false;
    }
    let after_void = trimmed[4..].trim_start();
    let Some(after_main) = after_void.strip_prefix("main") else {
        return false;
    };
    let after_main = after_main.trim_start();
    after_main.starts_with('(')
}

fn compile_shader(kind: gl::types::GLenum, src: &str) -> Result<gl::types::GLuint, GfxError> {
    let Ok(csrc) = CString::new(src) else {
        return Err(GfxError::Shader("custom shader contains a nul byte".into()));
    };
    unsafe {
        let id = gl::CreateShader(kind);
        gl::ShaderSource(id, 1, &csrc.as_ptr(), std::ptr::null());
        gl::CompileShader(id);
        let mut ok = 0;
        gl::GetShaderiv(id, gl::COMPILE_STATUS, &mut ok);
        if ok == 0 {
            let mut len = 0;
            gl::GetShaderiv(id, gl::INFO_LOG_LENGTH, &mut len);
            let msg = if len > 0 {
                let mut buf = vec![0u8; len as usize];
                gl::GetShaderInfoLog(
                    id,
                    len,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr() as *mut gl::types::GLchar,
                );
                while buf.last() == Some(&0) {
                    buf.pop();
                }
                String::from_utf8_lossy(&buf).into_owned()
            } else {
                "compile failed".into()
            };
            gl::DeleteShader(id);
            return Err(GfxError::Shader(msg));
        }
        Ok(id)
    }
}

pub struct CustomShader {
    prog: gl::types::GLuint,
    vao: gl::types::GLuint,
    vbo: gl::types::GLuint,
    u_mvp: gl::types::GLint,
    u_tex_size: gl::types::GLint,
    u_input_size: gl::types::GLint,
    u_orig_input_size: gl::types::GLint,
    u_output_size: gl::types::GLint,
    u_frame_count: gl::types::GLint,
    u_frame_dir: gl::types::GLint,
    has_color_attr: bool,
}

impl CustomShader {
    pub fn new(source: &str) -> Result<Self, GfxError> {
        let prep = preprocess_retroarch_glsl(source, crate::gl::es());
        let vs = compile_shader(gl::VERTEX_SHADER, &prep.vertex)?;
        let fs = match compile_shader(gl::FRAGMENT_SHADER, &prep.fragment) {
            Ok(fs) => fs,
            Err(e) => {
                unsafe { gl::DeleteShader(vs) };
                return Err(e);
            }
        };

        let prog = unsafe {
            let p = gl::CreateProgram();
            gl::AttachShader(p, vs);
            gl::AttachShader(p, fs);
            for (loc, name) in [
                (VERT_LOC, "VertexCoord"),
                (TEX_LOC, "TexCoord"),
                (COL_LOC, "COLOR"),
            ] {
                if let Ok(c) = CString::new(name) {
                    gl::BindAttribLocation(p, loc, c.as_ptr());
                }
            }
            gl::LinkProgram(p);
            gl::DeleteShader(vs);
            gl::DeleteShader(fs);
            let mut ok = 0;
            gl::GetProgramiv(p, gl::LINK_STATUS, &mut ok);
            if ok == 0 {
                let mut len = 0;
                gl::GetProgramiv(p, gl::INFO_LOG_LENGTH, &mut len);
                let msg = if len > 0 {
                    let mut buf = vec![0u8; len as usize];
                    gl::GetProgramInfoLog(
                        p,
                        len,
                        std::ptr::null_mut(),
                        buf.as_mut_ptr() as *mut gl::types::GLchar,
                    );
                    while buf.last() == Some(&0) {
                        buf.pop();
                    }
                    String::from_utf8_lossy(&buf).into_owned()
                } else {
                    "link failed".into()
                };
                gl::DeleteProgram(p);
                return Err(GfxError::Shader(msg));
            }
            p
        };

        let (u_mvp, u_tex_size, u_input_size, u_orig_input_size, u_output_size);
        let (u_frame_count, u_frame_dir, has_color_attr);
        let (mut vao, mut vbo) = (0, 0);

        unsafe {
            gl::UseProgram(prog);
            let u_tex = crate::gl::uniform_location(prog, "Texture");
            if u_tex >= 0 {
                gl::Uniform1i(u_tex, 0);
            }
            u_mvp = crate::gl::uniform_location(prog, "MVPMatrix");
            u_tex_size = crate::gl::uniform_location(prog, "TextureSize");
            u_input_size = crate::gl::uniform_location(prog, "InputSize");
            u_orig_input_size = crate::gl::uniform_location(prog, "OrigInputSize");
            u_output_size = crate::gl::uniform_location(prog, "OutputSize");
            u_frame_count = crate::gl::uniform_location(prog, "FrameCount");
            u_frame_dir = crate::gl::uniform_location(prog, "FrameDirection");

            for (name, val) in &prep.params {
                let loc = crate::gl::uniform_location(prog, name);
                if loc >= 0 {
                    gl::Uniform1f(loc, *val);
                }
            }

            has_color_attr = CString::new("COLOR")
                .map(|c| gl::GetAttribLocation(prog, c.as_ptr()) >= 0)
                .unwrap_or(false);

            if !crate::gl::es() {
                gl::GenVertexArrays(1, &mut vao);
                gl::BindVertexArray(vao);
            }
            gl::GenBuffers(1, &mut vbo);
            gl::BindBuffer(gl::ARRAY_BUFFER, vbo);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                (16 * std::mem::size_of::<f32>()) as isize,
                std::ptr::null(),
                gl::DYNAMIC_DRAW,
            );
            let stride = (4 * std::mem::size_of::<f32>()) as i32;
            gl::EnableVertexAttribArray(VERT_LOC);
            gl::VertexAttribPointer(VERT_LOC, 2, gl::FLOAT, gl::FALSE, stride, std::ptr::null());
            gl::EnableVertexAttribArray(TEX_LOC);
            gl::VertexAttribPointer(
                TEX_LOC,
                2,
                gl::FLOAT,
                gl::FALSE,
                stride,
                (2 * std::mem::size_of::<f32>()) as *const std::ffi::c_void,
            );
            if !crate::gl::es() {
                gl::BindVertexArray(0);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        }

        Ok(Self {
            prog,
            vao,
            vbo,
            u_mvp,
            u_tex_size,
            u_input_size,
            u_orig_input_size,
            u_output_size,
            u_frame_count,
            u_frame_dir,
            has_color_attr,
        })
    }

    pub fn draw(
        &self,
        tex: gl::types::GLuint,
        rect: (f32, f32, f32, f32),
        uv: [f32; 4],
        src_size: (f32, f32),
        fbo_scale: [f32; 2],
        frame_count: i32,
    ) {
        let (x, y, w, h) = rect;
        let sx = 2.0 * w / OUT_W as f32;
        let tx = 2.0 * x / OUT_W as f32 - 1.0;
        let sy = -2.0 * h / OUT_H as f32;
        let ty = 1.0 - 2.0 * y / OUT_H as f32;
        // Column-major 4x4 matrix matching RECT_VERT's top-left pixel mapping.
        let mvp: [f32; 16] = [
            sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, tx, ty, 0.0, 1.0,
        ];
        let (u0, v0, uw, vh) = (uv[0], uv[1], uv[2], uv[3]);
        let verts: [f32; 16] = [
            0.0,
            0.0,
            u0,
            v0,
            1.0,
            0.0,
            u0 + uw,
            v0,
            0.0,
            1.0,
            u0,
            v0 + vh,
            1.0,
            1.0,
            u0 + uw,
            v0 + vh,
        ];
        let input_w = uw * src_size.0;
        let input_h = vh * src_size.1;
        let out_w = w * fbo_scale[0];
        let out_h = h * fbo_scale[1];

        unsafe {
            let blend_was_on = gl::IsEnabled(gl::BLEND) != 0;
            // Some RetroArch shaders (e.g. lcd-grid-v2) write alpha = 0.0.
            gl::Disable(gl::BLEND);

            gl::UseProgram(self.prog);
            if self.u_mvp >= 0 {
                gl::UniformMatrix4fv(self.u_mvp, 1, gl::FALSE, mvp.as_ptr());
            }
            if self.u_tex_size >= 0 {
                gl::Uniform2f(self.u_tex_size, src_size.0, src_size.1);
            }
            if self.u_input_size >= 0 {
                gl::Uniform2f(self.u_input_size, input_w, input_h);
            }
            if self.u_orig_input_size >= 0 {
                gl::Uniform2f(self.u_orig_input_size, input_w, input_h);
            }
            if self.u_output_size >= 0 {
                gl::Uniform2f(self.u_output_size, out_w, out_h);
            }
            if self.u_frame_count >= 0 {
                gl::Uniform1i(self.u_frame_count, frame_count);
            }
            if self.u_frame_dir >= 0 {
                gl::Uniform1i(self.u_frame_dir, 1);
            }

            gl::ActiveTexture(gl::TEXTURE0);
            gl::BindTexture(gl::TEXTURE_2D, tex);

            if crate::gl::es() {
                gl::BindBuffer(gl::ARRAY_BUFFER, self.vbo);
                gl::BufferSubData(
                    gl::ARRAY_BUFFER,
                    0,
                    std::mem::size_of_val(&verts) as isize,
                    verts.as_ptr() as *const std::ffi::c_void,
                );
                let stride = (4 * std::mem::size_of::<f32>()) as i32;
                gl::EnableVertexAttribArray(VERT_LOC);
                gl::VertexAttribPointer(
                    VERT_LOC,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    stride,
                    std::ptr::null(),
                );
                gl::EnableVertexAttribArray(TEX_LOC);
                gl::VertexAttribPointer(
                    TEX_LOC,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    stride,
                    (2 * std::mem::size_of::<f32>()) as *const std::ffi::c_void,
                );
            } else {
                gl::BindVertexArray(self.vao);
                gl::BindBuffer(gl::ARRAY_BUFFER, self.vbo);
                gl::BufferSubData(
                    gl::ARRAY_BUFFER,
                    0,
                    std::mem::size_of_val(&verts) as isize,
                    verts.as_ptr() as *const std::ffi::c_void,
                );
            }

            if self.has_color_attr {
                gl::DisableVertexAttribArray(COL_LOC);
                gl::VertexAttrib4f(COL_LOC, 1.0, 1.0, 1.0, 1.0);
            }

            gl::DrawArrays(gl::TRIANGLE_STRIP, 0, 4);

            if crate::gl::es() {
                gl::DisableVertexAttribArray(TEX_LOC);
            } else {
                gl::BindVertexArray(0);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);

            if blend_was_on {
                gl::Enable(gl::BLEND);
            }
        }
    }
}

impl Drop for CustomShader {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteBuffers(1, &self.vbo);
            if !crate::gl::es() {
                gl::DeleteVertexArrays(1, &self.vao);
            }
            gl::DeleteProgram(self.prog);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_array_initializers_and_extracts_pragma_params_for_gles_and_desktop() {
        let src = "\
#version 130
#pragma parameter gain \"Gain\" 1.25 0.5 2.0 0.05
#pragma parameter BGR \"BGR\" 0 0 1 1

#if defined(VERTEX)
void main() {
    gl_Position = vec4(0.0);
}
#elif defined(FRAGMENT)
#ifdef PARAMETER_UNIFORM
uniform float gain;
uniform float BGR;
#else
#define gain 1.0
#define BGR 0
#endif
float coeffs_x[3] = float[](1.0, -2.0/3.0, 1.0/5.0);
void main()
{
    FragColor = vec4(coeffs_x[0] * gain);
}
#endif
";
        let es = preprocess_retroarch_glsl(src, true);
        assert!(es.vertex.starts_with("#version 100\n#define VERTEX\n"));
        assert!(es.fragment.contains("precision highp float;\n"));
        assert!(es.fragment.contains("#define PARAMETER_UNIFORM\n"));
        assert!(!es.fragment.contains("#version 130"));
        assert!(!es.fragment.contains("#pragma parameter"));
        assert!(es.fragment.contains("float coeffs_x[3];"));
        assert!(!es.fragment.contains("float[]("));
        assert!(es.fragment.contains("coeffs_x[0] = 1.0;"));
        assert!(es.fragment.contains("coeffs_x[1] = -2.0/3.0;"));
        assert!(es.fragment.contains("coeffs_x[2] = 1.0/5.0;"));
        assert_eq!(es.params, vec![("gain".into(), 1.25), ("BGR".into(), 0.0)]);

        let gl3 = preprocess_retroarch_glsl(src, false);
        assert!(gl3
            .vertex
            .starts_with("#version 330 core\n#define VERTEX\n"));
        assert!(gl3
            .fragment
            .starts_with("#version 330 core\n#define FRAGMENT\n"));
        assert!(gl3.fragment.contains("coeffs_x[0] = 1.0;"));
    }

    #[test]
    fn puts_precision_before_top_level_helper_functions_in_gles() {
        let src = "\
vec3 grayscale(vec3 col) { return vec3(dot(col, vec3(0.2126, 0.7152, 0.0722))); }
#if defined(VERTEX)
void main() { gl_Position = vec4(0.0); }
#elif defined(FRAGMENT)
void main() { gl_FragColor = vec4(grayscale(vec3(1.0)), 1.0); }
#endif
";
        let es = preprocess_retroarch_glsl(src, true);
        let prec_pos = es.fragment.find("precision highp float;").unwrap();
        let fn_pos = es.fragment.find("vec3 grayscale").unwrap();
        assert!(prec_pos < fn_pos);
    }
}
