// Entry point for the calculator bundle: exposes the classes Duelnote's
// host script needs as one global, `calc`.
import {calculate} from './calc/src/calc';
import {Generations} from './calc/src/data';
import {Field} from './calc/src/field';
import {Move} from './calc/src/move';
import {Pokemon as Battler} from './calc/src/pokemon';

(globalThis as any).calc = {calculate, Generations, Field, Move, Battler};
