export const snippets = {
  arithmetic: "world.log << 6 * 7",
  list: 'var/list/deck = list("Bridge", "Engineering")\nworld.log << deck[2]',
  coords: 'var/turf/T = locate(1, 1, 1)\nworld.log << "[T.x],[T.y],[T.z]"',
};
export const standardConfigs = [
  "dmrun.json",
  "config/config.txt",
  "config/game_options.txt",
  "config/admins.txt",
  "config/motd.txt",
];
