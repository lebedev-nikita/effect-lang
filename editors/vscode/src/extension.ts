// Registers .effect files with the TypeScript 7 language server, which type-checks them
// through the content mapper configured in the project's tsconfig.json.
import type { ExtensionAPI } from "typescript/vscode";
import * as vscode from "vscode";

const TYPESCRIPT_EXTENSION = "TypeScriptTeam.native-preview";

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  const typescript = vscode.extensions.getExtension<ExtensionAPI>(TYPESCRIPT_EXTENSION);
  if (typescript === undefined) {
    void vscode.window.showWarningMessage(
      `Effect Lang needs the TypeScript 7 extension (${TYPESCRIPT_EXTENSION}) for type checking.`,
    );
    return;
  }
  const api = await typescript.activate();
  context.subscriptions.push(api.registerContentMappers(context.extension.id, [{ extensions: [".effect"] }]));
}

export function deactivate(): void {}
