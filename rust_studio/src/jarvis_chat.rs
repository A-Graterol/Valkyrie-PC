use crate::profiles::AiConfig;
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Asistente IA Universal para Valkyrie-PC:
/// Soporta Gemini API, OpenAI-compatible (OpenAI/Groq/OpenRouter), Ollama local/LAN
/// y Motor Forense Local instantáneo (100% offline).
pub fn ask_jarvis_with_context(
    user_question: &str,
    live_context: &str,
    ai: &AiConfig,
) -> (String, String) {
    let prompt = format!(
        "Eres el asistente técnico de Valkyrie-PC (suite universal de optimización y diagnóstico para Windows).\n\
Responde en el mismo idioma del usuario, directo, técnico pero claro, en máximo 6 líneas y con pasos accionables.\n\n\
TELEMETRÍA EN VIVO DEL PC:\n{}\n\n\
PREGUNTA DEL USUARIO: {}\n\nRESPUESTA:",
        live_context, user_question
    );

    let prov = ai.provider.trim().to_lowercase();

    // 1) Gemini API (si el usuario configuró API Key)
    if (prov == "gemini" || (prov == "auto" && !ai.api_key.is_empty() && ai.api_key.starts_with("AIza")))
        && !ai.api_key.trim().is_empty()
    {
        let model = if ai.model.trim().is_empty() {
            "gemini-2.5-flash"
        } else {
            ai.model.trim()
        };
        if let Some(ans) = call_gemini_api(&prompt, ai.api_key.trim(), model) {
            return (ans, format!("Gemini IA ({})", model));
        }
    }

    // 2) OpenAI / Compatible (OpenAI, Groq, OpenRouter, LM Studio)
    if (prov == "openai" || (prov == "auto" && !ai.api_key.is_empty() && !ai.api_key.starts_with("AIza")))
        && !ai.api_key.trim().is_empty()
    {
        let endpoint = if ai.endpoint.trim().is_empty() || ai.endpoint.contains("11434") {
            "https://api.openai.com/v1/chat/completions"
        } else {
            ai.endpoint.trim()
        };
        let model = if ai.model.trim().is_empty() || ai.model.starts_with("gemini") {
            "gpt-4o-mini"
        } else {
            ai.model.trim()
        };
        if let Some(ans) = call_openai_compatible(&prompt, ai.api_key.trim(), endpoint, model) {
            return (ans, format!("IA Cloud ({})", model));
        }
    }

    // 3) Ollama local o LAN (http://127.0.0.1:11434 por defecto)
    if prov == "ollama" || prov == "auto" {
        let ep = if ai.endpoint.trim().is_empty() {
            "http://127.0.0.1:11434"
        } else {
            ai.endpoint.trim().trim_end_matches('/')
        };
        if let Some((ans, model_used)) = call_ollama_http(&prompt, ep, ai.model.trim()) {
            return (ans, format!("Ollama Local ({})", model_used));
        }
    }

    // 4) Fallback Forense Instantáneo Local (funciona 100% offline en cualquier PC)
    let fallback = build_local_forensic_answer(user_question, live_context);
    (fallback, "VALKYRIE Motor Forense Local".into())
}

fn is_valid_http_url(url: &str) -> bool {
    let u = url.trim();
    (u.starts_with("https://") || u.starts_with("http://"))
        && !u.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_safe_model_name(model: &str) -> bool {
    let m = model.trim();
    !m.is_empty()
        && m.len() <= 128
        && m.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'))
}

fn run_ps_with_stdin(script: &str, stdin_text: &str, envs: &[(&str, &str)]) -> Option<String> {
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().ok()?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(stdin_text.as_bytes());
    }
    let out = child.wait_with_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if txt.is_empty() { None } else { Some(txt) }
}

fn call_gemini_api(prompt: &str, api_key: &str, model: &str) -> Option<String> {
    if !is_safe_model_name(model) || api_key.trim().is_empty() {
        return None;
    }
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$p = [Console]::In.ReadToEnd()
$uri = "https://generativelanguage.googleapis.com/v1beta/models/$($env:VK_AI_MODEL):generateContent?key=$($env:VK_AI_KEY)"
$body = @{ contents = @(@{ parts = @(@{ text = $p }) }) } | ConvertTo-Json -Depth 6
$res = Invoke-RestMethod -Method Post -Uri $uri -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 20
$res.candidates[0].content.parts[0].text
"#;
    run_ps_with_stdin(ps, prompt, &[("VK_AI_KEY", api_key.trim()), ("VK_AI_MODEL", model.trim())])
}

fn call_openai_compatible(prompt: &str, api_key: &str, endpoint: &str, model: &str) -> Option<String> {
    if !is_valid_http_url(endpoint) || !is_safe_model_name(model) || api_key.trim().is_empty() {
        return None;
    }
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$p = [Console]::In.ReadToEnd()
$hdr = @{ Authorization = "Bearer $($env:VK_AI_KEY)" }
$body = @{ model = $env:VK_AI_MODEL; messages = @(@{ role = 'user'; content = $p }); max_tokens = 320; temperature = 0.3 } | ConvertTo-Json -Depth 5
$res = Invoke-RestMethod -Method Post -Uri $env:VK_AI_ENDPOINT -Headers $hdr -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 20
$res.choices[0].message.content
"#;
    run_ps_with_stdin(
        ps,
        prompt,
        &[
            ("VK_AI_KEY", api_key.trim()),
            ("VK_AI_MODEL", model.trim()),
            ("VK_AI_ENDPOINT", endpoint.trim()),
        ],
    )
}

fn call_ollama_http(prompt: &str, base_url: &str, preferred_model: &str) -> Option<(String, String)> {
    let clean_base = base_url.trim().trim_end_matches('/');
    if !is_valid_http_url(clean_base) {
        return None;
    }
    let ps = r#"
$ProgressPreference='SilentlyContinue'; $ErrorActionPreference='Stop';
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;
$p = [Console]::In.ReadToEnd()
$tags = Invoke-RestMethod -Uri "$($env:VK_OLLAMA_URL)/api/tags" -TimeoutSec 3
$models = @($tags.models | Where-Object { $_.name -notmatch 'embed' } | ForEach-Object { $_.name })
if ($models.Count -eq 0) { exit 1 }
$pref = $env:VK_AI_MODEL
$chosen = if ($pref -and ($models -contains $pref)) { $pref } else { $models[0] }
$body = @{ model = $chosen; prompt = $p; stream = $false; options = @{ num_predict = 260; temperature = 0.3 } } | ConvertTo-Json -Depth 4
$res = Invoke-RestMethod -Method Post -Uri "$($env:VK_OLLAMA_URL)/api/generate" -ContentType 'application/json; charset=utf-8' -Body ([Text.Encoding]::UTF8.GetBytes($body)) -TimeoutSec 20
Write-Output ("MODEL:" + $chosen)
Write-Output $res.response
"#;
    let raw = run_ps_with_stdin(
        ps,
        prompt,
        &[("VK_OLLAMA_URL", clean_base), ("VK_AI_MODEL", preferred_model.trim())],
    )?;
    let mut lines = raw.lines();
    let first = lines.next()?;
    if !first.starts_with("MODEL:") {
        return None;
    }
    let model = first.trim_start_matches("MODEL:").to_string();
    let ans: String = lines.collect::<Vec<_>>().join("\n").trim().to_string();
    if ans.is_empty() { None } else { Some((ans, model)) }
}

/// Prueba la conexión al proveedor de IA configurado sin modificar ajustes.
pub fn test_ai_connection(ai: &AiConfig) -> Result<String, String> {
    let prov = ai.provider.trim().to_lowercase();
    let key = ai.api_key.trim();
    let ping = "Responde únicamente con la palabra OK.";

    if (prov == "gemini" || (prov == "auto" && !key.is_empty() && key.starts_with("AIza")))
        && !key.is_empty()
    {
        let model = if ai.model.trim().is_empty() { "gemini-2.5-flash" } else { ai.model.trim() };
        return match call_gemini_api(ping, key, model) {
            Some(ans) => Ok(format!("✅ Gemini IA ({}) conectado: {}", model, ans.chars().take(60).collect::<String>())),
            None => Err(format!("No se pudo conectar con Gemini IA ({}). Verifica API Key y modelo.", model)),
        };
    }

    if (prov == "openai" || (prov == "auto" && !key.is_empty() && !key.starts_with("AIza")))
        && !key.is_empty()
    {
        let endpoint = if ai.endpoint.trim().is_empty() || ai.endpoint.contains("11434") {
            "https://api.openai.com/v1/chat/completions"
        } else {
            ai.endpoint.trim()
        };
        let model = if ai.model.trim().is_empty() || ai.model.starts_with("gemini") {
            "gpt-4o-mini"
        } else {
            ai.model.trim()
        };
        return match call_openai_compatible(ping, key, endpoint, model) {
            Some(ans) => Ok(format!("✅ IA Cloud ({}) conectado: {}", model, ans.chars().take(60).collect::<String>())),
            None => Err(format!("No se pudo conectar con {} ({}). Verifica endpoint y API Key.", endpoint, model)),
        };
    }

    if prov == "ollama" || prov == "auto" {
        let ep = if ai.endpoint.trim().is_empty() {
            "http://127.0.0.1:11434"
        } else {
            ai.endpoint.trim().trim_end_matches('/')
        };
        return match call_ollama_http(ping, ep, ai.model.trim()) {
            Some((ans, m)) => Ok(format!("✅ Ollama Local ({}) conectado: {}", m, ans.chars().take(60).collect::<String>())),
            None => Err(format!("No se detectó Ollama activo en {}. (Fallback offline disponible)", ep)),
        };
    }

    Ok("✅ Modo Forense Local Offline activo (no requiere API Key ni conexión a Internet).".into())
}

fn build_local_forensic_answer(q: &str, ctx: &str) -> String {
    let ql = q.to_lowercase();
    if ql.contains("lent") || ql.contains("pega") || ql.contains("lag") || ql.contains("juego") || ql.contains("fps") {
        format!(
            "Analicé tus sensores en este instante:\n{}\n\n\
👉 Recomendación rápida:\n\
1) Pulsa '⚡ Gaming Boost Ahora' para recortar RAM ociosa y cerrar overlays.\n\
2) Revisa en '04 // Red & Ping' o '14 // Speedtest' si el jitter o la latencia subió.\n\
3) Si un juego usa mal la GPU, fíjalo en tu GPU de alto rendimiento en '02 // Procesos'.",
            ctx
        )
    } else if ql.contains("disco") || ql.contains("espacio") || ql.contains("lleno") || ql.contains("gb") {
        format!(
            "Estado actual de almacenamiento y sistema:\n{}\n\n\
👉 Acción recomendada:\n\
1) Abre '13 // Limpieza Profunda' para limpiar cachés de navegadores (Chrome/Brave/Edge/Firefox) sin perder cookies.\n\
2) Usa el Treemap en '13 // Limpieza Profunda' o '07 // Explorador de Discos' para ubicar carpetas gigantes.",
            ctx
        )
    } else if ql.contains("calor") || ql.contains("temp") || ql.contains("calient") {
        format!(
            "Lectura térmica en vivo:\n{}\n\n\
👉 Acción recomendada:\n\
Si la GPU o CPU supera 80°C en reposo, revisa flujo de aire/ventiladores y cierra procesos con alto consumo en '02 // Procesos'.",
            ctx
        )
    } else {
        format!(
            "Telemetría actual de tu equipo:\n{}\n\n\
💡 Consejo: Puedes configurar tu propia API Key de Gemini, OpenAI u Ollama local en '10 // Personalizar' para respuestas IA generativas completas, o consultarme sobre lag, temperaturas, discos o errores BSOD.",
            ctx
        )
    }
}
