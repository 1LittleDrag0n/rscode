// Loaded by the packaged typescript-language-features extension in its normal (non-TSGO) registration.
const path = require('node:path');
const languages = ['typescript', 'typescriptreact', 'javascript', 'javascriptreact'];

function useTsrs(config, plugins) {
	return config.get('js/ts.experimental.useTsrs', true) && !plugins.length
		&& !['js/ts.tsdk.path', 'typescript.tsdk', 'js/ts.tsserver.node.path', 'typescript.tsserver.nodePath'].some(key => config.get(key));
}
exports.useTsrs = useTsrs;

// Feed the same lazy activation hook as tsserver. Base commands and task providers retain the
// upstream Lazy and switch the window to tsserver if they actually need its protocol.
exports.create = function (pluginManager, lazyClientHost) {
	const vscode = require('vscode');
	if (!useTsrs(vscode.workspace.getConfiguration(), pluginManager.plugins)) return undefined;

	let disposed = false;
	let client;
	async function start() {
		if (disposed || lazyClientHost.hasValue) return;
		try {
			const { LanguageClient } = require('vscode-languageclient/node');
			const command = path.join(__dirname, '../tsrs', process.platform === 'win32' ? 'tsrs.exe' : 'tsrs');
			client = new LanguageClient('tsrs', 'TypeScript (tsrs)', { command, args: ['--lsp', '--stdio'] }, {
				documentSelector: languages.map(language => ({ language })),
			});
			await client.start();
		} catch (error) {
			if (!disposed) {
				console.error('Cannot start tsrs, falling back to tsserver', error);
				void lazyClientHost.value;
			}
		}
	}
	return {
		activation: new (require('./utils/lazy').Lazy)(start),
		dispose() {
			if (disposed) return;
			disposed = true;
			client?.dispose().catch(error => console.error('Cannot stop tsrs', error));
		},
	};
};
