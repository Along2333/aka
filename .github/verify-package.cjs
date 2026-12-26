const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const root = process.argv[2];
const expected = new Set([
  'Aka.exe', 'aka-core.exe', 'WebView2Loader.dll', 'Start-Aka.ps1', 'Recover-Memory.ps1',
  'LICENSE', 'THIRD_PARTY_LICENSES.md', 'README.md', 'README_zh.md', 'CHANGELOG.md',
  ...fs.readdirSync('docs/releases').filter(n => /^v\d+\.\d+\.\d+\.md$/.test(n)).map(n => 'docs/releases/' + n)
]);
const sensitive = /(?:sk-[A-Za-z0-9_-]{24,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{40,}|-----BEGIN (?:RSA |EC |OPENSSH )?PRIVATE KEY-----\s+[A-Za-z0-9+/]{32,}|[a-z]:[\\/]users[\\/](?!runneradmin[\\/]|runner[\\/]|public[\\/])[^\\/\0\r\n]{1,60}[\\/])/i;
for (const entry of fs.readdirSync(root, {recursive:true, withFileTypes:true})) {
  const file = path.join(entry.parentPath, entry.name);
  const name = path.relative(root, file).split(path.sep).join('/');
  if (entry.isDirectory() && ['docs','docs/releases'].includes(name)) continue;
  if (!entry.isFile() || !expected.delete(name)) throw Error('Unexpected entry ' + name);
  const data = fs.readFileSync(file);
  const bytes = data.toString('latin1');
  if (!data.length || sensitive.test(bytes) || sensitive.test(bytes.replace(/([^\x00])\x00/g, ''))) throw Error('Review required for ' + name);
  console.log(crypto.createHash('sha256').update(data).digest('hex'), name);
}
if (expected.size) throw Error('Missing files ' + [...expected].join(', '));
