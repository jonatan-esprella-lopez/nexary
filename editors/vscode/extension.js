// Minimal zero-dependency VS Code client bridge for nexary-lsp (JSON-RPC 2.0 stdio)
const cp = require('child_process');
const vscode = require('vscode');

let lspProc = null;

function activate(context) {
  const cfg = vscode.workspace.getConfiguration('nexary');
  const lspPath = cfg.get('lsp.path', 'nexary-lsp');
  const channel = vscode.window.createOutputChannel('NEXARY LSP');

  const cmd = vscode.commands.registerCommand('nexary.restartLsp', () => {
    stopLsp();
    startLsp(lspPath, channel);
  });
  context.subscriptions.push(cmd, channel);
  startLsp(lspPath, channel);
}

function startLsp(lspPath, channel) {
  try {
    lspProc = cp.spawn(lspPath, [], { stdio: 'pipe' });
    channel.appendLine(`Started nexary-lsp (${lspPath}, pid=${lspProc.pid})`);
    lspProc.stderr.on('data', (chunk) => channel.append(chunk.toString()));
    lspProc.on('exit', (code) => {
      channel.appendLine(`nexary-lsp exited with code ${code}`);
      lspProc = null;
    });
  } catch (err) {
    channel.appendLine(`Failed to launch nexary-lsp: ${err.message}`);
  }
}

function stopLsp() {
  if (lspProc) {
    lspProc.kill();
    lspProc = null;
  }
}

function deactivate() {
  stopLsp();
}

module.exports = { activate, deactivate };
