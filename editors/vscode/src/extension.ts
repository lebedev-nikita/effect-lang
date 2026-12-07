// Registers .effect files with the TypeScript 7 language server, which type-checks them
// through the content mapper configured in the project's tsconfig.json, and formats them with
// the compiler from the project's dependencies.
import { createRequire } from "node:module";
import { join } from "node:path";

import type { ExtensionAPI } from "typescript/vscode";
import * as vscode from "vscode";

const TYPESCRIPT_EXTENSION = "TypeScriptTeam.native-preview";

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  context.subscriptions.push(
    vscode.languages.registerDocumentFormattingEditProvider("effect", {
      provideDocumentFormattingEdits,
    }),
  );
  const typescript = vscode.extensions.getExtension<ExtensionAPI>(TYPESCRIPT_EXTENSION);
  if (typescript === undefined) {
    void vscode.window.showWarningMessage(
      `Effect Lang needs the TypeScript 7 extension (${TYPESCRIPT_EXTENSION}) for type checking.`,
    );
    return;
  }
  const api = await typescript.activate();
  context.subscriptions.push(
    api.registerContentMappers(context.extension.id, [{ extensions: [".effect"] }]),
  );
}

export function deactivate(): void {}

/** `format` of @effect-lang/core, which reads the project's Prettier or Oxfmt configuration. */
type Format = (
  source: string,
  path: string,
) => { readonly code?: string; readonly bug?: string };

/** The formatter of the compiler that the workspace folder depends on. */
const formatterFor = (folder: string): Format | undefined => {
  try {
    const fromFolder = createRequire(join(folder, "package.json"));
    return (fromFolder("@effect-lang/core") as { format?: Format }).format;
  } catch {
    return undefined;
  }
};

let warned = false;

function provideDocumentFormattingEdits(document: vscode.TextDocument): vscode.TextEdit[] {
  if (
    !vscode.workspace.getConfiguration("effectLang", document).get<boolean>("format.enable", true)
  ) {
    return [];
  }
  const folder = vscode.workspace.getWorkspaceFolder(document.uri);
  const format = folder === undefined ? undefined : formatterFor(folder.uri.fsPath);
  if (format === undefined) {
    if (!warned) {
      warned = true;
      void vscode.window.showWarningMessage(
        "Effect Lang formats with the project's @effect-lang/core; install it in the workspace.",
      );
    }
    return [];
  }
  const source = document.getText();
  const result = format(source, document.uri.fsPath);
  // The formatter would have changed the code: a bug in it, which the user should see and report.
  if (result.bug !== undefined) void vscode.window.showErrorMessage(result.bug);
  // A file with a syntax error stays as it is; the error is reported by type checking.
  if (result.code === undefined || result.code === source) return [];
  const all = new vscode.Range(document.positionAt(0), document.positionAt(source.length));
  return [vscode.TextEdit.replace(all, result.code)];
}
