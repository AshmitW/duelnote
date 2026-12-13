// Duelnote's side of the calculator: takes one request as JSON, returns one
// result as JSON. Runs after the calculator bundle, which defines `calc`.
(function () {
  const gen = calc.Generations.get(0);

  function battler(p) {
    const mon = new calc.Battler(gen, p.species, {
      nature: p.nature || undefined,
      evs: p.sps || {},
      item: p.item || undefined,
      ability: p.ability || undefined,
      boosts: p.boosts || {},
      status: p.status || '',
      overrides: p.types && p.types.length ? {types: p.types} : undefined,
    });
    if (p.hpPercent != null) {
      mon.originalCurHP = Math.max(1, Math.floor(mon.maxHP() * p.hpPercent / 100));
    }
    if (p.hp != null) mon.originalCurHP = p.hp;
    return mon;
  }

  // Damage can be one number, 16 rolls, or one list of rolls per hit;
  // reduce it to 16 totals.
  function rolls(damage) {
    if (typeof damage === 'number') return [damage];
    if (damage.length && Array.isArray(damage[0])) {
      return damage[0].map((_, i) => damage.reduce((sum, hit) => sum + hit[i], 0));
    }
    return damage.slice();
  }

  globalThis.duelnoteCalc = function (json) {
    const req = JSON.parse(json);
    const attacker = battler(req.attacker);
    const defender = battler(req.defender);
    const move = new calc.Move(gen, req.move, {isCrit: !!req.crit});
    const f = req.field || {};
    const field = new calc.Field({
      gameType: f.doubles ? 'Doubles' : 'Singles',
      weather: f.weather || undefined,
      terrain: f.terrain || undefined,
      isTrickRoom: !!f.trickRoom,
      attackerSide: {isTailwind: !!f.attackerTailwind, isHelpingHand: !!f.helpingHand},
      defenderSide: {
        isTailwind: !!f.defenderTailwind,
        isReflect: !!f.reflect,
        isLightScreen: !!f.lightScreen,
        isProtected: false,
      },
    });
    const result = calc.calculate(gen, attacker, defender, move, field);
    let ko = '';
    let desc = '';
    try {
      ko = result.kochance().text;
      desc = result.desc();
    } catch (e) {
      // Status moves and immunities have no description.
    }
    return JSON.stringify({
      rolls: rolls(result.damage),
      defenderHp: defender.curHP(),
      defenderMaxHp: defender.maxHP(),
      ko: ko,
      desc: desc,
      attackerSpeed: attacker.rawStats.spe,
      attackerStats: ['hp', 'atk', 'def', 'spa', 'spd', 'spe'].map((k) => attacker.rawStats[k]),
      defenderSpeed: defender.rawStats.spe,
    });
  };
})();
