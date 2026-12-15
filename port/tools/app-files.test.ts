import { expect, test } from 'bun:test';
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { bundleBuiltin, copyHoisted, packageNotice } from './app-files.ts';
import { inertPackages } from './shipped-files.ts';
import { vscodeSrc } from './vscode-src.ts';

// A pnpm store: each package in .pnpm/<name>@<version>/node_modules/<name>, its dependencies linked beside it.
function pnpmPackage(store: string, name: string, version: string, dependencies: Record<string, string>) {
	const dir = join(store, `${name}@${version}/node_modules/${name}`);
	mkdirSync(dir, { recursive: true });
	writeFileSync(join(dir, 'package.json'), JSON.stringify({ name, version, dependencies }));
	for (const [dependency, dependencyVersion] of Object.entries(dependencies)) {
		const at = join(store, `${name}@${version}/node_modules/${dependency}`);
		symlinkSync(relative(dirname(at), join(store, `${dependency}@${dependencyVersion}/node_modules/${dependency}`)), at);
	}
}

test('copyHoisted lays out real folders as npm hoists them, nesting a second version and ending cycles', () => {
	const tmp = mkdtempSync(join(tmpdir(), 'hoist-'));
	const store = join(tmp, 'source/node_modules/.pnpm');
	// a -> b -> c@2, b -> a (a cycle); the root also needs c@1.
	pnpmPackage(store, 'a', '1', { b: '1' });
	pnpmPackage(store, 'b', '1', { a: '1', c: '2' });
	pnpmPackage(store, 'c', '1', {});
	pnpmPackage(store, 'c', '2', {});
	for (const [name, version] of [['a', '1'], ['c', '1']]) {
		symlinkSync(relative(join(tmp, 'source/node_modules'), join(store, `${name}@${version}/node_modules/${name}`)), join(tmp, 'source/node_modules', name));
	}
	const root = join(tmp, 'out');
	const copied = copyHoisted(join(tmp, 'source'), ['c', 'a'], root);
	const version = (path: string) => JSON.parse(readFileSync(join(root, path, 'package.json'), 'utf8')).version;
	expect([...copied.keys()]).toEqual(['c', 'a']);
	expect([version('node_modules/a'), version('node_modules/b'), version('node_modules/c'), version('node_modules/b/node_modules/c')]).toEqual(['1', '1', '1', '2']);
	expect(existsSync(join(root, 'node_modules/b/node_modules/a'))).toBe(false);
	expect(lstatSync(join(root, 'node_modules/b')).isSymbolicLink()).toBe(false);
	rmSync(tmp, { recursive: true, force: true });
});

test('copyHoisted keeps the root version when a different version is visited first', () => {
	const tmp = mkdtempSync(join(tmpdir(), 'hoist-order-'));
	try {
		const source = join(tmp, 'source');
		const store = join(source, 'node_modules/.pnpm');
		pnpmPackage(store, 'a', '1', { b: '2' });
		pnpmPackage(store, 'b', '1', {});
		pnpmPackage(store, 'b', '2', {});
		for (const [name, version] of [['a', '1'], ['b', '1']]) {
			const at = join(source, 'node_modules', name);
			symlinkSync(relative(dirname(at), join(store, `${name}@${version}/node_modules/${name}`)), at);
		}
		const root = join(tmp, 'out');
		copyHoisted(source, ['a', 'b'], root);
		const fromRoot = createRequire(join(root, 'entry.js'));
		const fromA = createRequire(join(root, 'node_modules/a/entry.js'));
		expect(fromRoot('b/package.json').version).toBe('1');
		expect(fromA('b/package.json').version).toBe('2');
	} finally {
		rmSync(tmp, { recursive: true, force: true });
	}
});

// An upstream extensions folder whose esbuild-extension-common.mts `run` is `runSource`, with one built-in, `fake`.
function fakeExtensions(runSource: string) {
	const tmp = mkdtempSync(join(tmpdir(), 'bundle-'));
	const extension = join(tmp, 'extensions/fake');
	mkdirSync(join(extension, 'src'), { recursive: true });
	writeFileSync(join(extension, 'package.json'), JSON.stringify({ name: 'fake', main: './out/extension' }));
	writeFileSync(join(tmp, 'extensions/esbuild-extension-common.mts'), runSource);
	return { tmp, extension, target: join(tmp, 'app/extensions/fake') };
}

test('bundleBuiltin fails when the build writes no bundle, as runBuild logs its errors without throwing', async () => {
	const { tmp, extension, target } = fakeExtensions('export async function run() {}');
	await expect(bundleBuiltin(extension, target)).rejects.toThrow('esbuild wrote no dist/extension.js for fake');
	rmSync(tmp, { recursive: true, force: true });
});

test('bundleBuiltin keeps the inert packages external, points main at dist and returns the inlined packages', async () => {
	const { tmp, extension, target } = fakeExtensions(`
		import { mkdirSync, writeFileSync } from 'node:fs';
		import { join } from 'node:path';
		export async function run(config, args) {
			globalThis.bundleOptions = config.additionalOptions;
			const dist = join(args[args.indexOf('--outputRoot') + 1], 'dist');
			mkdirSync(dist, { recursive: true });
			writeFileSync(join(dist, 'extension.js'), '');
			const inputs = { 'src/extension.ts': {}, '../node_modules/.pnpm/semver@7.5.2/node_modules/semver/index.js': {}, '../node_modules/@vscode/sync-api-client/lib/main.js': {} };
			for (const plugin of config.additionalOptions.plugins) plugin.setup({ onEnd: callback => callback({ metafile: { inputs } }) });
		}`);
	const semver = join(tmp, 'extensions/node_modules/.pnpm/semver@7.5.2/node_modules/semver');
	const syncApiClient = join(tmp, 'extensions/node_modules/@vscode/sync-api-client');
	mkdirSync(semver, { recursive: true });
	mkdirSync(syncApiClient, { recursive: true });
	const inlined = await bundleBuiltin(extension, target);
	const options = (globalThis as { bundleOptions?: { external: string[]; sourcemap: boolean } }).bundleOptions!;
	expect(options.external).toEqual(['vscode', '@vscode/internal-github', ...inertPackages]);
	expect(options.sourcemap).toBe(false);
	expect(JSON.parse(readFileSync(join(target, 'package.json'), 'utf8')).main).toBe('./dist/extension');
	expect([...inlined]).toEqual([['semver', realpathSync(semver)], ['@vscode/sync-api-client', realpathSync(syncApiClient)]]);
	rmSync(tmp, { recursive: true, force: true });
});

// Upstream's extensions folder after its pnpm install, as package-app and package-linux take it.
const typescriptFeatures = join(vscodeSrc, 'extensions/typescript-language-features');
test.skipIf(!existsSync(join(vscodeSrc, 'extensions/node_modules/esbuild')))('typescript-language-features ships bundled as upstream ships it, with the dist/extension.js and the text vue.volar looks for (rscode#422)', async () => {
	// require.resolve gives the real path: tmpdir() is a link on macOS.
	const target = realpathSync(mkdtempSync(join(tmpdir(), 'bundle-')));
	const inlined = await bundleBuiltin(typescriptFeatures, target);
	// vue.volar 3.4.1 extensions/vscode/src/extension.ts `patchTypeScriptExtension`: the path it resolves, then the
	// patterns its module transform rewrites, which only the minified bundle has.
	expect(require.resolve('./dist/extension.js', { paths: [target] })).toBe(join(target, 'dist/extension.js'));
	const code = readFileSync(join(target, 'dist/extension.js'), 'utf8');
	const id = String.raw`[\w$]+(?:\.[\w$]+)?`;
	for (const pattern of [
		String.raw`"javascriptreact",${id}=\[${id},${id},${id},${id}\]`,
		String.raw`\.languages\.match\(\[${id},${id},${id},${id}\]`,
		String.raw`\.languages\.match\(\[${id},${id}\]`,
		String.raw`registerExtensionLanguageProvider\(${id},${id}\)\{`,
		String.raw`.RelativePattern\(${id},"\*\*\/\*\.\{ts,tsx,js,jsx`,
		String.raw`"--globalPlugins",[\w$]+\.plugins`,
	]) {
		expect(code).toMatch(new RegExp(pattern));
	}
	// The telemetry packages are required, so the host serves its inert copies, and their endpoints are not inlined.
	for (const name of inertPackages) {
		expect(code).toContain(`require("${name}")`);
	}
	expect(code).not.toContain('browser.events.data.microsoft.com');
	expect(code).not.toContain('exp-tas.com');
	expect(existsSync(join(target, 'dist/extension.js.map'))).toBe(false);
	expect([...inlined.keys()]).toContain('semver');
	expect([...inlined.keys()].filter(name => inertPackages.includes(name))).toEqual([]);
	// Their notices go to ThirdPartyNotices.txt: each has a license file.
	for (const [name, path] of inlined) {
		expect(packageNotice(name, path)).toContain(name);
	}
	rmSync(target, { recursive: true, force: true });
}, 120_000);
