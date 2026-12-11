import { vrchatPasswordUrl, vrchatRegisterUrl } from './vrchatWebUrls';

export const AVTRDB_AVATAR_SEARCH_URL =
    'https://api.avtrdb.com/v3/avatar/search/vrcx';
export const OPENROUTER_API_BASE_URL = 'https://openrouter.ai/api/v1';

const links: Record<string, string> = {
    wiki: 'https://github.com/Map1en/VRCX-0/wiki',
    // This project (VRCX-0-Syn); the wiki stays upstream's.
    github: 'https://github.com/GRIMREAPER35487/VRCX-0-Syn',
    issues: 'https://github.com/GRIMREAPER35487/VRCX-0-Syn/issues',
    releases: 'https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases',
    contributorsApi:
        'https://api.github.com/repos/GRIMREAPER35487/VRCX-0-Syn/contributors?per_page=100',
    license:
        'https://github.com/GRIMREAPER35487/VRCX-0-Syn/blob/master/LICENSE',
    discord: 'https://discord.gg/fehKP3SVPN',
    vrchatStatus: 'https://status.vrchat.com/',
    vrchatDocsConfigurationFile:
        'https://docs.vrchat.com/docs/configuration-file',
    vrchatDocsLaunchOptions: 'https://docs.vrchat.com/docs/launch-options',
    vrchatPassword: vrchatPasswordUrl(),
    vrchatRegister: vrchatRegisterUrl(),
    communityThemesRepository:
        'https://github.com/Map1en/VRCX-0-Community-Themes',
    communityThemesIndex:
        'https://raw.githubusercontent.com/Map1en/VRCX-0-Community-Themes/master/themes/index.json',
    communityThemesStatsApi: 'https://theme.vrcx-0.dev'
};

export { links };
