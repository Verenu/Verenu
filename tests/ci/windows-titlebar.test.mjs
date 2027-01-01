import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { root } from '../../scripts/verification/identity.mjs';

const read = file => fs.readFileSync(`${root}/src-tauri/${file}`, 'utf8');
const project = read('native/windows/Verenu.WindowsChrome.vcxproj');
const build = read('build.rs');

// Verenu once shipped the Windows App SDK and still asked for the one installed on the PC,
// so it quit at launch where there was none.
test('the Windows title bar needs nothing installed on the PC', () => {
  const bridge = read('native/windows/extended_titlebar.cpp');
  assert.doesNotMatch(bridge, /MddBootstrap/, 'the bootstrapper only finds an installed runtime');
  assert.match(project, /<WindowsAppSDKSelfContained>true</);
  assert.match(project, /'Release'">MultiThreaded<\/RuntimeLibrary>/, 'the bridge must not need the Visual C++ runtime');
  assert.match(build, /MANIFESTINPUT[^;]*WindowsAppSDK\.manifest/, 'Verenu.exe must list the classes of the shipped DLLs');
});

test('the shipped Windows App SDK files are the versions the bridge is built with', () => {
  const shipped = [...build.matchAll(/"(Microsoft\.WindowsAppSDK\.\w+)"/g)].map(match => match[1]);
  const referenced = [...project.matchAll(/<PackageReference Include="(Microsoft\.WindowsAppSDK[^"]*)" Version="[\d.]+"/g)].map(match => match[1]);
  assert.ok(shipped.length > 0);
  assert.deepEqual(shipped, referenced);
});
