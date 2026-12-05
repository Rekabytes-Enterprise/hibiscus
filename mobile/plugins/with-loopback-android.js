const { withAndroidManifest, withDangerousMod } = require('expo/config-plugins');
const fs = require('node:fs/promises');
const path = require('node:path');

// adb reverse forwards this address over the attached device connection.
module.exports = function withLoopbackAndroid(config) {
  config = withAndroidManifest(config, (mod) => {
    const app = mod.modResults.manifest.application[0];
    app.$['android:networkSecurityConfig'] = '@xml/hibiscus_network_security';
    return mod;
  });
  return withDangerousMod(config, ['android', async (mod) => {
    const writeConfig = async (sourceSet, domains) => {
      const directory = path.join(mod.modRequest.platformProjectRoot, 'app/src', sourceSet, 'res/xml');
      await fs.mkdir(directory, { recursive: true });
      const entries = domains.map((domain) => `    <domain includeSubdomains="false">${domain}</domain>`).join('\n');
      await fs.writeFile(path.join(directory, 'hibiscus_network_security.xml'), `<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
  <base-config cleartextTrafficPermitted="false" />
  <domain-config cleartextTrafficPermitted="true">
${entries}
  </domain-config>
</network-security-config>
`);
    };
    await writeConfig('main', ['127.0.0.1']);
    // The debug build also needs Metro on the emulator's host alias.
    await writeConfig('debug', ['127.0.0.1', 'localhost', '10.0.2.2']);
    return mod;
  }]);
};
