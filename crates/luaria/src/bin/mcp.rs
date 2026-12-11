//! Servidor MCP por stdio para consultar o log local do Mocktail.
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{File, Metadata};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const PROTOCOLOS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const MARCA: &str = "[FLog::CreatorOutput]";
const MAX_LINHA: usize = 16 * 1024;
const MAX_LIMITE: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    session: String,
    offset: u64,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Consulta {
    after: Option<Cursor>,
    limit: Option<usize>,
}

struct Log {
    caminho: PathBuf,
    // Manter o descritor aberto impede o reúso do inode entre consultas.
    anterior: Option<File>,
    tamanho: u64,
    inicio: u128,
    geracao: u64,
}

impl Log {
    fn abrir(&mut self) -> io::Result<(File, Metadata, String)> {
        let arquivo = File::open(&self.caminho)?;
        let meta = arquivo.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("log is not a regular file"));
        }
        let anterior = self.anterior.as_ref().map(File::metadata).transpose()?;
        let mesmo = anterior.is_some_and(|m| m.dev() == meta.dev() && m.ino() == meta.ino());
        if !mesmo || meta.len() < self.tamanho {
            self.anterior = Some(arquivo.try_clone()?);
            self.geracao += 1;
        }
        self.tamanho = meta.len();
        let sessao = format!("{:x}-{:x}", self.inicio, self.geracao);
        Ok((arquivo, meta, sessao))
    }

    fn status(&mut self) -> io::Result<Value> {
        match self.abrir() {
            Ok((_, meta, sessao)) => Ok(json!({
                "available": true, "session": sessao, "size_bytes": meta.len()
            })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({"available": false})),
            Err(e) => Err(e),
        }
    }

    fn pagina(&mut self, consulta: Consulta) -> io::Result<Value> {
        let limite = consulta.limit.unwrap_or(50);
        if !(1..=MAX_LIMITE).contains(&limite) {
            return Err(io::Error::other("limit must be between 1 and 100"));
        }
        let (mut arquivo, meta, sessao) = self.abrir()?;
        let mut pos = 0;
        let mut reiniciou = false;
        if let Some(cursor) = consulta.after {
            if cursor.session == sessao {
                if cursor.offset > meta.len() {
                    return Err(io::Error::other("cursor beyond end of log"));
                }
                pos = cursor.offset;
            } else {
                reiniciou = true;
            }
        }
        arquivo.seek(SeekFrom::Start(pos))?;
        // Uma consulta termina mesmo se o jogo escreve mais rápido que a leitura.
        let mut leitor = BufReader::new(std::io::Read::take(arquivo, meta.len() - pos));
        let mut linhas = Vec::new();
        let mut previa = Vec::new();
        let mut pendente = 0u64;
        while linhas.len() < limite {
            let trecho = leitor.fill_buf()?;
            if trecho.is_empty() {
                break;
            }
            let fim = memchr::memchr(b'\n', trecho);
            let n = fim.unwrap_or(trecho.len());
            let copiar = n.min(MAX_LINHA - previa.len());
            previa.extend_from_slice(&trecho[..copiar]);
            let consumido = n + usize::from(fim.is_some());
            leitor.consume(consumido);
            pendente += consumido as u64;
            if fim.is_some() {
                if let Some((_, texto)) = String::from_utf8_lossy(&previa).split_once(MARCA) {
                    let mut texto = texto
                        .trim_start_matches(' ')
                        .trim_end_matches('\r')
                        .to_owned();
                    if pendente - 1 > MAX_LINHA as u64 {
                        texto.push('…');
                    }
                    linhas.push(texto);
                }
                // Uma linha parcial no fim do arquivo só avança o cursor quando terminada.
                pos += pendente;
                pendente = 0;
                previa.clear();
            }
        }
        Ok(json!({
            "lines": linhas, "next": {"session": sessao, "offset": pos},
            "session_changed": reiniciou
        }))
    }
}

fn ferramentas() -> Value {
    json!({"tools": [
        {"name":"status", "description":"Check whether the local Mocktail log is available.",
         "inputSchema":{"type":"object","properties":{},"additionalProperties":false}},
        {"name":"game_output", "description":"Read complete CreatorOutput lines. Pass next as after to continue. A changed session restarts at the beginning. Lines are capped at 16 KiB.",
         "inputSchema":{"type":"object","additionalProperties":false,"properties":{
             "after":{"type":"object","additionalProperties":false,"required":["session","offset"],
                      "properties":{"session":{"type":"string"},"offset":{"type":"integer","minimum":0}}},
             "limit":{"type":"integer","minimum":1,"maximum":MAX_LIMITE,"default":50}
         }}}
    ]})
}

fn chamada(log: &mut Log, params: &Value) -> Result<Value, (i32, String)> {
    let args = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let resultado = match params.get("name").and_then(Value::as_str) {
        Some("status") if args == json!({}) => log.status(),
        Some("status") => return Err((-32602, "status takes no arguments".into())),
        Some("game_output") => {
            let consulta = serde_json::from_value(args).map_err(|e| (-32602, e.to_string()))?;
            log.pagina(consulta)
        }
        _ => return Err((-32602, "unknown tool".into())),
    };
    let erro = resultado.is_err();
    let texto = resultado
        .map(|v| v.to_string())
        .unwrap_or_else(|e| e.to_string());
    Ok(json!({"content":[{"type":"text","text":texto}],"isError":erro}))
}

fn erro(id: Value, codigo: i32, mensagem: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":codigo,"message":mensagem}})
}

fn responder(log: &mut Log, linha: &str) -> Option<Value> {
    let pedido: Value = match serde_json::from_str(linha) {
        Ok(v) => v,
        Err(_) => return Some(erro(Value::Null, -32700, "parse error")),
    };
    let metodo = pedido.get("method").and_then(Value::as_str);
    if pedido["jsonrpc"] != "2.0" || metodo.is_none() {
        return Some(erro(Value::Null, -32600, "invalid request"));
    }
    let id = pedido.get("id")?.clone(); // notificações não recebem resposta
    if !id.is_string() && !id.is_i64() && !id.is_u64() {
        return Some(erro(Value::Null, -32600, "invalid request id"));
    }
    let params = &pedido["params"];
    let resultado = match metodo.unwrap() {
        "initialize" => {
            let pedido = params["protocolVersion"].as_str().unwrap_or("");
            let versao = if PROTOCOLOS.contains(&pedido) {
                pedido
            } else {
                PROTOCOLOS[0]
            };
            Ok(json!({"protocolVersion":versao,"capabilities":{"tools":{}},
                "serverInfo":{"name":"luaria-mcp","version":env!("CARGO_PKG_VERSION")}}))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(ferramentas()),
        "tools/call" => chamada(log, params),
        _ => Err((-32601, "method not found".into())),
    };
    Some(match resultado {
        Ok(value) => json!({"jsonrpc":"2.0","id":id,"result":value}),
        Err((codigo, mensagem)) => erro(id, codigo, &mensagem),
    })
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let caminho = match (args.next(), args.next(), args.next()) {
        (None, None, None) => PathBuf::from("logs/mocktail_run.log"),
        (Some(flag), Some(path), None) if flag == "--log" => PathBuf::from(path),
        _ => {
            eprintln!("Usage: luaria-mcp [--log PATH]");
            std::process::exit(2);
        }
    };
    let mut log = Log {
        caminho,
        anterior: None,
        tamanho: 0,
        inicio: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        geracao: 0,
    };
    let mut saida = io::stdout().lock();
    for linha in io::stdin().lock().lines() {
        if let Some(resposta) = responder(&mut log, &linha?) {
            writeln!(saida, "{resposta}")?;
            saida.flush()?;
        }
    }
    Ok(())
}
