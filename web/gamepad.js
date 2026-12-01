// Cross-browser Gamepad API mapper & rumble bridge for Chrome and Firefox.
// Supports both `mapping === "standard"` and raw Firefox evdev/HID controllers.

export const GP_SOUTH = 1 << 0;
export const GP_EAST = 1 << 1;
export const GP_WEST = 1 << 2;
export const GP_NORTH = 1 << 3;
export const GP_LB = 1 << 4;
export const GP_RB = 1 << 5;
export const GP_L3 = 1 << 6;
export const GP_R3 = 1 << 7;
export const GP_START = 1 << 8;
export const GP_SELECT = 1 << 9;
export const GP_DPAD_UP = 1 << 10;
export const GP_DPAD_DOWN = 1 << 11;
export const GP_DPAD_LEFT = 1 << 12;
export const GP_DPAD_RIGHT = 1 << 13;

// Per-gamepad resting trigger calibration (for raw Linux evdev axes resting at -1.0 vs 0.0).
const triggerBaselineByIndex = new Map();

function readAnalogTriggerAxis(gpKey, rawVal) {
  if (typeof rawVal !== 'number' || Number.isNaN(rawVal)) return 0.0;
  let baseline = triggerBaselineByIndex.get(gpKey);
  if (baseline === undefined) {
    // Capture resting axis value on first observation; raw evdev triggers rest at -1.0.
    baseline = rawVal < -0.5 ? -1.0 : 0.0;
    triggerBaselineByIndex.set(gpKey, baseline);
  }
  if (baseline < -0.5) {
    return Math.max(0.0, Math.min(1.0, (rawVal + 1.0) * 0.5));
  }
  return Math.max(0.0, Math.min(1.0, rawVal));
}

function btnPressed(gp, idx) {
  const b = gp.buttons && gp.buttons[idx];
  return Boolean(b && (b.pressed || b.value > 0.5));
}

function btnValue(gp, idx) {
  const b = gp.buttons && gp.buttons[idx];
  if (!b) return 0.0;
  if (typeof b.value === 'number' && b.value > 0) return Math.min(1.0, b.value);
  return b.pressed ? 1.0 : 0.0;
}

function axisVal(gp, idx) {
  const v = gp.axes && gp.axes[idx];
  return typeof v === 'number' && !Number.isNaN(v) ? Math.max(-1.0, Math.min(1.0, v)) : 0.0;
}

function isRealGamepad(gp) {
  if (!gp || !gp.connected) return false;
  const idLower = (gp.id || '').toLowerCase();
  // Filter out RGB mice / keyboards / audio remotes exposing phantom HID gamepad nodes.
  if (gp.buttons.length < 4 && gp.axes.length < 2) return false;
  if (idLower.includes('mouse') && !idLower.includes('controller')) return false;
  return true;
}

function mapStandardGamepad(gp) {
  let mask = 0;
  if (btnPressed(gp, 0)) mask |= GP_SOUTH;
  if (btnPressed(gp, 1)) mask |= GP_EAST;
  if (btnPressed(gp, 2)) mask |= GP_WEST;
  if (btnPressed(gp, 3)) mask |= GP_NORTH;
  if (btnPressed(gp, 4)) mask |= GP_LB;
  if (btnPressed(gp, 5)) mask |= GP_RB;
  if (btnPressed(gp, 8)) mask |= GP_SELECT;
  if (btnPressed(gp, 9) || btnPressed(gp, 16)) mask |= GP_START;
  if (btnPressed(gp, 10)) mask |= GP_L3;
  if (btnPressed(gp, 11)) mask |= GP_R3;
  if (btnPressed(gp, 12)) mask |= GP_DPAD_UP;
  if (btnPressed(gp, 13)) mask |= GP_DPAD_DOWN;
  if (btnPressed(gp, 14)) mask |= GP_DPAD_LEFT;
  if (btnPressed(gp, 15)) mask |= GP_DPAD_RIGHT;

  return {
    lx: axisVal(gp, 0),
    ly: -axisVal(gp, 1),
    rx: axisVal(gp, 2),
    ry: -axisVal(gp, 3),
    lt: btnValue(gp, 6),
    rt: btnValue(gp, 7),
    mask,
    modeLabel: 'Standard',
  };
}

function mapNonStandardGamepad(gp) {
  const idLower = (gp.id || '').toLowerCase();
  const isSony =
    idLower.includes('054c') ||
    idLower.includes('dualshock') ||
    idLower.includes('dualsense') ||
    idLower.includes('playstation') ||
    idLower.includes('wireless controller');
  const isXboxEvdev =
    !isSony && gp.axes.length >= 6 && gp.buttons.length >= 9 && gp.buttons.length <= 13;

  let mask = 0;
  let lx = axisVal(gp, 0);
  let ly = -axisVal(gp, 1);
  let rx = 0.0;
  let ry = 0.0;
  let lt = 0.0;
  let rt = 0.0;

  if (isSony) {
    // Firefox Linux/HID raw layout for DualShock 4 & DualSense:
    // Buttons: 0=Cross(South), 1=Circle(East), 2=Triangle(North) or Square depending on driver;
    // Standard evdev kernel hid-playstation: 0=Cross, 1=Circle, 2=Triangle, 3=Square, 4=L1, 5=R1, 6=L2, 7=R2, 8=Share, 9=Options, 11=L3, 12=R3
    // Older hid-sony: 0=Square, 1=Cross, 2=Circle, 3=Triangle, 4=L1, 5=R1, 6=L2, 7=R2, 8=Share, 9=Options, 10=L3, 11=R3
    if (gp.buttons.length >= 16) {
      if (btnPressed(gp, 0)) mask |= GP_SOUTH;
      if (btnPressed(gp, 1)) mask |= GP_EAST;
      if (btnPressed(gp, 2)) mask |= GP_WEST;
      if (btnPressed(gp, 3)) mask |= GP_NORTH;
      if (btnPressed(gp, 4)) mask |= GP_LB;
      if (btnPressed(gp, 5)) mask |= GP_RB;
      if (btnPressed(gp, 8)) mask |= GP_SELECT;
      if (btnPressed(gp, 9)) mask |= GP_START;
      if (btnPressed(gp, 10)) mask |= GP_L3;
      if (btnPressed(gp, 11)) mask |= GP_R3;
      if (btnPressed(gp, 12)) mask |= GP_DPAD_UP;
      if (btnPressed(gp, 13)) mask |= GP_DPAD_DOWN;
      if (btnPressed(gp, 14)) mask |= GP_DPAD_LEFT;
      if (btnPressed(gp, 15)) mask |= GP_DPAD_RIGHT;
      rx = axisVal(gp, 2);
      ry = -axisVal(gp, 3);
      lt = btnValue(gp, 6);
      rt = btnValue(gp, 7);
    } else {
      const has13Buttons = gp.buttons.length >= 13;
      if (has13Buttons) {
        if (btnPressed(gp, 0)) mask |= GP_SOUTH;
        if (btnPressed(gp, 1)) mask |= GP_EAST;
        if (btnPressed(gp, 2)) mask |= GP_NORTH;
        if (btnPressed(gp, 3)) mask |= GP_WEST;
        if (btnPressed(gp, 11)) mask |= GP_L3;
        if (btnPressed(gp, 12)) mask |= GP_R3;
      } else {
        if (btnPressed(gp, 0)) mask |= GP_WEST;
        if (btnPressed(gp, 1)) mask |= GP_SOUTH;
        if (btnPressed(gp, 2)) mask |= GP_EAST;
        if (btnPressed(gp, 3)) mask |= GP_NORTH;
        if (btnPressed(gp, 10)) mask |= GP_L3;
        if (btnPressed(gp, 11)) mask |= GP_R3;
      }
      if (btnPressed(gp, 4)) mask |= GP_LB;
      if (btnPressed(gp, 5)) mask |= GP_RB;
      if (btnPressed(gp, 8)) mask |= GP_SELECT;
      if (btnPressed(gp, 9)) mask |= GP_START;

      rx = axisVal(gp, 3);
      ry = -axisVal(gp, 4);
      lt = Math.max(btnValue(gp, 6), readAnalogTriggerAxis(`${gp.index}:lt`, axisVal(gp, 2)));
      rt = Math.max(btnValue(gp, 7), readAnalogTriggerAxis(`${gp.index}:rt`, axisVal(gp, 5)));
    }
  } else if (isXboxEvdev) {
    // Firefox Linux evdev raw XInput layout (xpad / xone / Bluetooth Xbox):
    // 0=A, 1=B, 2=X, 3=Y, 4=LB, 5=RB, 6=Back/Select, 7=Start, 8=Guide, 9=L3, 10=R3
    if (btnPressed(gp, 0)) mask |= GP_SOUTH;
    if (btnPressed(gp, 1)) mask |= GP_EAST;
    if (btnPressed(gp, 2)) mask |= GP_WEST;
    if (btnPressed(gp, 3)) mask |= GP_NORTH;
    if (btnPressed(gp, 4)) mask |= GP_LB;
    if (btnPressed(gp, 5)) mask |= GP_RB;
    if (btnPressed(gp, 6)) mask |= GP_SELECT;
    if (btnPressed(gp, 7)) mask |= GP_START;
    if (btnPressed(gp, 9)) mask |= GP_L3;
    if (btnPressed(gp, 10)) mask |= GP_R3;

    rx = axisVal(gp, 3);
    ry = -axisVal(gp, 4);
    lt = readAnalogTriggerAxis(`${gp.index}:lt`, axisVal(gp, 2));
    rt = readAnalogTriggerAxis(`${gp.index}:rt`, axisVal(gp, 5));
  } else {
    // Generic fallback for other controllers (Switch Pro, 8BitDo, DirectInput, Vita)
    if (btnPressed(gp, 0)) mask |= GP_SOUTH;
    if (btnPressed(gp, 1)) mask |= GP_EAST;
    if (btnPressed(gp, 2)) mask |= GP_WEST;
    if (btnPressed(gp, 3)) mask |= GP_NORTH;
    if (btnPressed(gp, 4)) mask |= GP_LB;
    if (btnPressed(gp, 5)) mask |= GP_RB;
    if (btnPressed(gp, 8)) mask |= GP_SELECT;
    if (btnPressed(gp, 9)) mask |= GP_START;
    if (btnPressed(gp, 10)) mask |= GP_L3;
    if (btnPressed(gp, 11)) mask |= GP_R3;
    if (btnPressed(gp, 12)) mask |= GP_DPAD_UP;
    if (btnPressed(gp, 13)) mask |= GP_DPAD_DOWN;
    if (btnPressed(gp, 14)) mask |= GP_DPAD_LEFT;
    if (btnPressed(gp, 15)) mask |= GP_DPAD_RIGHT;

    rx = gp.axes.length >= 4 ? axisVal(gp, 2) : 0.0;
    ry = gp.axes.length >= 4 ? -axisVal(gp, 3) : 0.0;
    lt = btnValue(gp, 6);
    rt = btnValue(gp, 7);
  }

  // Raw Linux HID/evdev D-Pad hat axes (axes[6]=X, axes[7]=Y)
  if (gp.axes.length >= 8) {
    const dx = axisVal(gp, 6);
    const dy = axisVal(gp, 7);
    if (dy < -0.5) mask |= GP_DPAD_UP;
    if (dy > 0.5) mask |= GP_DPAD_DOWN;
    if (dx < -0.5) mask |= GP_DPAD_LEFT;
    if (dx > 0.5) mask |= GP_DPAD_RIGHT;
  }

  // Some drivers encode D-Pad as a single hat axis on axes[9]
  if (gp.axes.length >= 10) {
    const hat = gp.axes[9];
    if (typeof hat === 'number' && hat >= -1.05 && hat <= 1.05) {
      if (Math.abs(hat - -1.0) < 0.15) mask |= GP_DPAD_UP;
      else if (Math.abs(hat - -0.714) < 0.15) mask |= GP_DPAD_UP | GP_DPAD_RIGHT;
      else if (Math.abs(hat - -0.428) < 0.15) mask |= GP_DPAD_RIGHT;
      else if (Math.abs(hat - -0.143) < 0.15) mask |= GP_DPAD_DOWN | GP_DPAD_RIGHT;
      else if (Math.abs(hat - 0.143) < 0.15) mask |= GP_DPAD_DOWN;
      else if (Math.abs(hat - 0.428) < 0.15) mask |= GP_DPAD_DOWN | GP_DPAD_LEFT;
      else if (Math.abs(hat - 0.714) < 0.15) mask |= GP_DPAD_LEFT;
      else if (Math.abs(hat - 1.0) < 0.15) mask |= GP_DPAD_UP | GP_DPAD_LEFT;
    }
  }

  return {
    lx,
    ly,
    rx,
    ry,
    lt,
    rt,
    mask,
    modeLabel: 'Auto-Mapped',
  };
}

function getConnectedGamepads() {
  if (!navigator.getGamepads) return [];
  const raw = navigator.getGamepads();
  const list = [];
  for (let i = 0; i < raw.length; i++) {
    if (isRealGamepad(raw[i])) {
      list.push(raw[i]);
    }
  }
  return list;
}

export function initGamepadListeners(onChange) {
  window.addEventListener('gamepadconnected', (e) => {
    triggerBaselineByIndex.delete(`${e.gamepad.index}:lt`);
    triggerBaselineByIndex.delete(`${e.gamepad.index}:rt`);
    if (onChange) onChange(true, e.gamepad);
  });
  window.addEventListener('gamepaddisconnected', (e) => {
    triggerBaselineByIndex.delete(`${e.gamepad.index}:lt`);
    triggerBaselineByIndex.delete(`${e.gamepad.index}:rt`);
    if (onChange) onChange(false, e.gamepad);
  });
}

export function pollGamepads() {
  const pads = getConnectedGamepads();
  if (pads.length === 0) {
    return {
      connected: false,
      count: 0,
      primaryName: '',
      mappingLabel: '',
      hasRumble: false,
      lx: 0,
      ly: 0,
      rx: 0,
      ry: 0,
      lt: 0,
      rt: 0,
      mask: 0,
    };
  }

  let bestLx = 0;
  let bestLy = 0;
  let bestRx = 0;
  let bestRy = 0;
  let maxLt = 0;
  let maxRt = 0;
  let combinedMask = 0;
  let hasRumble = false;

  const primary = pads[0];
  let primaryMapping = 'Standard';

  for (let i = 0; i < pads.length; i++) {
    const gp = pads[i];
    const mapped =
      gp.mapping === 'standard' ? mapStandardGamepad(gp) : mapNonStandardGamepad(gp);
    if (i === 0) {
      primaryMapping = mapped.modeLabel;
    }
    if (Math.hypot(mapped.lx, mapped.ly) > Math.hypot(bestLx, bestLy)) {
      bestLx = mapped.lx;
      bestLy = mapped.ly;
    }
    if (Math.hypot(mapped.rx, mapped.ry) > Math.hypot(bestRx, bestRy)) {
      bestRx = mapped.rx;
      bestRy = mapped.ry;
    }
    maxLt = Math.max(maxLt, mapped.lt);
    maxRt = Math.max(maxRt, mapped.rt);
    combinedMask |= mapped.mask;

    if (
      (gp.vibrationActuator && typeof gp.vibrationActuator.playEffect === 'function') ||
      (gp.hapticActuators && gp.hapticActuators.length > 0)
    ) {
      hasRumble = true;
    }
  }

  return {
    connected: true,
    count: pads.length,
    primaryName: primary.id || 'Gamepad',
    mappingLabel: primaryMapping,
    hasRumble,
    lx: bestLx,
    ly: bestLy,
    rx: bestRx,
    ry: bestRy,
    lt: maxLt,
    rt: maxRt,
    mask: combinedMask >>> 0,
  };
}

export function triggerRumble(strong, weak, durationMs) {
  const pads = getConnectedGamepads();
  const dur = Math.max(20, Math.min(2000, durationMs | 0));
  const sMag = Math.max(0.0, Math.min(1.0, strong));
  const wMag = Math.max(0.0, Math.min(1.0, weak));

  for (const gp of pads) {
    try {
      if (gp.vibrationActuator && typeof gp.vibrationActuator.playEffect === 'function') {
        const res = gp.vibrationActuator.playEffect('dual-rumble', {
          startDelay: 0,
          duration: dur,
          weakMagnitude: wMag,
          strongMagnitude: sMag,
        });
        if (res && typeof res.catch === 'function') {
          res.catch(() => {});
        }
      } else if (gp.hapticActuators && gp.hapticActuators.length > 0) {
        const actuator = gp.hapticActuators[0];
        if (actuator && typeof actuator.pulse === 'function') {
          const res = actuator.pulse(Math.max(sMag, wMag), dur);
          if (res && typeof res.catch === 'function') {
            res.catch(() => {});
          }
        }
      }
    } catch {
      // Ignore unsupported actuator errors
    }
  }
}
