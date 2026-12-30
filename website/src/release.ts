export const repository = 'https://github.com/mengdehong/GiliGili';
export const publish = import.meta.env.MODE === 'publish';
export const version = publish ? '@VERSION@' : '最新正式版';
export const notes = `${repository}/releases/${publish ? 'tag/' + version : 'latest'}`;
export const github = `${repository}/releases/${publish ? 'download/' + version : 'latest/download'}/`;
export const downloads = publish ? '@MIRROR@/' : github;
export const demoBase = (import.meta.env.PUBLIC_DEMO_BASE || '').replace(/\/+$/, '');
