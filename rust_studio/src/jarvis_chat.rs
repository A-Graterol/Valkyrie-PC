use crate::profiles::AiConfig;
use serde_json::json;
use std::time::Duration;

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

fn http_agent(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("Valkyrie-PC/10.5")
        .build()
}

/// Asistente IA Universal para Valkyrie-PC (HTTP 100% nativo en Rust via `ureq`, 0 PowerShell):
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

fn call_gemini_api(prompt: &str, api_key: &str, model: &str) -> Option<String> {
    if !is_safe_model_name(model) || api_key.trim().is_empty() {
        return None;
    }
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model.trim()
    );
    let body = json!({
        "contents": [{ "parts": [{ "text": prompt }] }]
    });
    let resp = http_agent(20)
        .post(&url)
        .set("x-goog-api-key", api_key.trim())
        .send_json(body)
        .ok()?;
    let val: serde_json::Value = resp.into_json().ok()?;
    let txt = val
        .get("candidates")?
        .get(0)?
        .get("content")?
        .get("parts")?
        .get(0)?
        .get("text")?
        .as_str()?
        .trim()
        .to_string();
    if txt.is_empty() { None } else { Some(txt) }
}

fn call_openai_compatible(prompt: &str, api_key: &str, endpoint: &str, model: &str) -> Option<String> {
    if !is_valid_http_url(endpoint) || !is_safe_model_name(model) || api_key.trim().is_empty() {
        return None;
    }
    let body = json!({
        "model": model.trim(),
        "messages": [{ "role": "user", "content": prompt }],
        "max_tokens": 320,
        "temperature": 0.3
    });
    let resp = http_agent(20)
        .post(endpoint.trim())
        .set("Authorization", &format!("Bearer {}", api_key.trim()))
        .send_json(body)
        .ok()?;
    let val: serde_json::Value = resp.into_json().ok()?;
    let txt = val
        .get("choices")?
        .get(0)?
        .get("message")?
        .get("content")?
        .as_str()?
        .trim()
        .to_string();
    if txt.is_empty() { None } else { Some(txt) }
}

fn call_ollama_http(prompt: &str, base_url: &str, preferred_model: &str) -> Option<(String, String)> {
    let clean_base = base_url.trim().trim_end_matches('/');
    if !is_valid_http_url(clean_base) {
        return None;
    }
    let tags_resp = http_agent(3)
        .get(&format!("{}/api/tags", clean_base))
        .call()
        .ok()?;
    let tags_val: serde_json::Value = tags_resp.into_json().ok()?;
    let models: Vec<String> = tags_val
        .get("models")?
        .as_array()?
        .iter()
        .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
        .filter(|n| !n.to_ascii_lowercase().contains("embed"))
        .map(|s| s.to_string())
        .collect();
    if models.is_empty() {
        return None;
    }
    let pref = preferred_model.trim();
    let chosen = if !pref.is_empty() && models.iter().any(|m| m == pref) {
        pref.to_string()
    } else {
        models[0].clone()
    };

    let gen_body = json!({
        "model": chosen,
        "prompt": prompt,
        "stream": false,
        "options": { "num_predict": 260, "temperature": 0.3 }
    });
    let gen_resp = http_agent(20)
        .post(&format!("{}/api/generate", clean_base))
        .send_json(gen_body)
        .ok()?;
    let gen_val: serde_json::Value = gen_resp.into_json().ok()?;
    let ans = gen_val.get("response")?.as_str()?.trim().to_string();
    if ans.is_empty() { None } else { Some((ans, chosen)) }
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
1. Activa el botón '⚡ Gaming Boost' arriba para recortar RAM ociosa y poner energía en Alto Rendimiento.\n\
2. Revisa en 'Procesos' si algún navegador o app de fondo consume mucha CPU/RAM.\n\
3. En 'Red & Ping Gaming' comprueba si hay jitter o pérdida de paquetes.",
            ctx
        )
    } else if ql.contains("disco") || ql.contains("espacio") || ql.contains("lleno") || ql.contains("c:") {
        format!(
            "Estado de discos actual:\n{}\n\n\
👉 Para liberar espacio rápido sin riesgos:\n\
1. Ve a 'Limpieza por Carpeta' y escanea cachés temporales y shaders.\n\
2. Usa 'Explorador de Discos' -> 'Archivos Gigantes' o 'Juegos' para mover títulos pesados a otro disco.",
            ctx
        )
    } else if ql.contains("temp") || ql.contains("calient") || ql.contains("ventilador") {
        format!(
            "Lectura térmica en vivo:\n{}\n\n\
👉 Si tu CPU o GPU supera 85 °C en carga prolongada, verifica la curva de ventiladores, limpieza de polvo y cambia al perfil Silencioso/Equilibrado cuando no juegues.",
            ctx
        )
    } else {
        format!(
            "Diagnóstico instantáneo de tu PC (Motor Forense Local):\n{}\n\n\
💡 Consejo: Puedes conectar Google Gemini, OpenAI/Groq o Ollama en 'Personalizar' para respuestas conversacionales extendidas, o preguntarme sobre lag, temperaturas, discos o red.",
            ctx
        )
    }
}
