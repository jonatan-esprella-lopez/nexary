// Zero-dependency VS Code JSON-RPC 2.0 LSP client for `nexary-lsp`.
// Supports live diagnostics (NX100-NX600), hover, completion, go-to-definition, and formatting.
const cp = require('child_process');
const vscode = require('vscode');

class NexaryLspClient {
  constructor(lspPath, channel, diagnostics) {
    this.lspPath = lspPath;
    this.channel = channel;
    this.diagnostics = diagnostics;
    this.proc = null;
    this.nextId = 1;
    this.pending = new Map();
    this.buffer = Buffer.alloc(0);
  }

  start() {
    this.stop();
    try {
      this.proc = cp.spawn(this.lspPath, [], { stdio: 'pipe' });
      this.channel.appendLine(`Started nexary-lsp (${this.lspPath}, pid=${this.proc.pid})`);
      this.proc.stdout.on('data', (chunk) => this._onData(chunk));
      this.proc.stderr.on('data', (chunk) => this.channel.append(chunk.toString('utf8')));
      this.proc.on('exit', (code) => {
        this.channel.appendLine(`nexary-lsp exited with code ${code}`);
        for (const { reject } of this.pending.values()) {
          reject(new Error('nexary-lsp exited'));
        }
        this.pending.clear();
        this.proc = null;
      });
      this.request('initialize', { processId: process.pid, rootUri: null, capabilities: {} })
        .then(() => this.notify('initialized', {}))
        .catch((err) => this.channel.appendLine(`LSP initialize error: ${err.message}`));
    } catch (err) {
      this.channel.appendLine(`Failed to launch nexary-lsp: ${err.message}`);
    }
  }

  stop() {
    if (this.proc) {
      try {
        this.notify('exit', {});
      } catch (_) {}
      this.proc.kill();
      this.proc = null;
    }
  }

  _send(payload) {
    if (!this.proc || !this.proc.stdin.writable) return false;
    const body = Buffer.from(JSON.stringify(payload), 'utf8');
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, 'ascii');
    this.proc.stdin.write(Buffer.concat([header, body]));
    return true;
  }

  notify(method, params) {
    this._send({ jsonrpc: '2.0', method, params });
  }

  request(method, params) {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      if (!this._send({ jsonrpc: '2.0', id, method, params })) {
        reject(new Error('nexary-lsp not running'));
        return;
      }
      this.pending.set(id, { resolve, reject });
    });
  }

  _onData(chunk) {
    this.buffer = Buffer.concat([this.buffer, chunk]);
    while (true) {
      const sepIdx = this.buffer.indexOf('\r\n\r\n');
      if (sepIdx === -1) break;
      const headerStr = this.buffer.slice(0, sepIdx).toString('ascii');
      const match = /Content-Length:\s*(\d+)/i.exec(headerStr);
      if (!match) {
        this.buffer = this.buffer.slice(sepIdx + 4);
        continue;
      }
      const len = parseInt(match[1], 10);
      const total = sepIdx + 4 + len;
      if (this.buffer.length < total) break;
      const bodyStr = this.buffer.slice(sepIdx + 4, total).toString('utf8');
      this.buffer = this.buffer.slice(total);
      try {
        this._handleMessage(JSON.parse(bodyStr));
      } catch (err) {
        this.channel.appendLine(`Invalid LSP JSON: ${err.message}`);
      }
    }
  }

  _handleMessage(msg) {
    if (typeof msg.id !== 'undefined' && this.pending.has(msg.id)) {
      const { resolve, reject } = this.pending.get(msg.id);
      this.pending.delete(msg.id);
      if (msg.error) reject(new Error(msg.error.message || 'LSP error'));
      else resolve(msg.result);
      return;
    }
    if (msg.method === 'textDocument/publishDiagnostics' && msg.params) {
      const uri = vscode.Uri.parse(msg.params.uri);
      const items = (msg.params.diagnostics || []).map((d) => {
        const range = new vscode.Range(
          d.range.start.line,
          d.range.start.character,
          d.range.end.line,
          d.range.end.character
        );
        const diag = new vscode.Diagnostic(range, d.message, vscode.DiagnosticSeverity.Error);
        diag.code = d.code;
        diag.source = d.source || 'nexary';
        return diag;
      });
      this.diagnostics.set(uri, items);
    }
  }
}

let client = null;

function activate(context) {
  const cfg = vscode.workspace.getConfiguration('nexary');
  const lspPath = cfg.get('lsp.path', 'nexary-lsp');
  const channel = vscode.window.createOutputChannel('NEXARY LSP');
  const diagnostics = vscode.languages.createDiagnosticCollection('nexary');
  client = new NexaryLspClient(lspPath, channel, diagnostics);
  client.start();

  const selector = { language: 'nexary', scheme: 'file' };

  const syncOpen = (doc) => {
    if (doc.languageId === 'nexary' && client) {
      client.notify('textDocument/didOpen', {
        textDocument: {
          uri: doc.uri.toString(),
          languageId: 'nexary',
          version: doc.version,
          text: doc.getText(),
        },
      });
    }
  };
  vscode.workspace.textDocuments.forEach(syncOpen);

  context.subscriptions.push(
    channel,
    diagnostics,
    vscode.commands.registerCommand('nexary.restartLsp', () => client && client.start()),
    vscode.workspace.onDidOpenTextDocument(syncOpen),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId === 'nexary' && client) {
        client.notify('textDocument/didChange', {
          textDocument: { uri: e.document.uri.toString(), version: e.document.version },
          contentChanges: [{ text: e.document.getText() }],
        });
      }
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (doc.languageId === 'nexary' && client) {
        client.notify('textDocument/didSave', { textDocument: { uri: doc.uri.toString() } });
      }
    }),
    vscode.languages.registerHoverProvider(selector, {
      async provideHover(doc, pos) {
        if (!client) return null;
        const res = await client
          .request('textDocument/hover', {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          })
          .catch(() => null);
        if (!res || !res.contents) return null;
        const val = typeof res.contents === 'string' ? res.contents : res.contents.value;
        return new vscode.Hover(new vscode.MarkdownString(val));
      },
    }),
    vscode.languages.registerCompletionItemProvider(selector, {
      async provideCompletionItems(doc, pos) {
        if (!client) return [];
        const res = await client
          .request('textDocument/completion', {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          })
          .catch(() => []);
        return (Array.isArray(res) ? res : []).map((it) => {
          const ci = new vscode.CompletionItem(it.label);
          ci.detail = it.detail;
          return ci;
        });
      },
    }),
    vscode.languages.registerDefinitionProvider(selector, {
      async provideDefinition(doc, pos) {
        if (!client) return null;
        const res = await client
          .request('textDocument/definition', {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          })
          .catch(() => null);
        if (!res || !res.uri || !res.range) return null;
        return new vscode.Location(
          vscode.Uri.parse(res.uri),
          new vscode.Range(
            res.range.start.line,
            res.range.start.character,
            res.range.end.line,
            res.range.end.character
          )
        );
      },
    }),
    vscode.languages.registerDocumentFormattingEditProvider(selector, {
      async provideDocumentFormattingEdits(doc) {
        if (!client) return [];
        const res = await client
          .request('textDocument/formatting', {
            textDocument: { uri: doc.uri.toString() },
          })
          .catch(() => []);
        return (Array.isArray(res) ? res : []).map(
          (ed) =>
            new vscode.TextEdit(
              new vscode.Range(
                ed.range.start.line,
                ed.range.start.character,
                ed.range.end.line,
                ed.range.end.character
              ),
              ed.newText
            )
        );
      },
    })
  );
}

function deactivate() {
  if (client) {
    client.stop();
    client = null;
  }
}

module.exports = { activate, deactivate };
