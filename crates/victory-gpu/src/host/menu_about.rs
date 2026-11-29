//! What the F1 menu says of the line picked: three lines under the list, for every setting and
//! every action line (`every_setting_says_what_it_does` in `menu.rs` checks it). Texts after
//! trustno1-coder/VIctory-NVIDIA's menu (GPL-3.0), reworded where our switch differs.

/// The three lines about the setting `var`; blank where it has none.
pub(super) fn item(var: &str) -> [&'static str; 3] {
    match var {
        "VICTORY_MENU_DLSS" => [
            "NVIDIA DLSS: THE GAME DRAWS A SMALLER PICTURE AND DLSS",
            "UPSCALES IT. QUALITY LOOKS BEST, PERFORMANCE IS FASTER.",
            "NEEDS AN RTX CARD. OFF: THE PICTURE AS THE GAME DRAWS IT.",
        ],
        "VICTORY_MENU_FRAMEGEN" => [
            "ADDS FRAMES MADE BETWEEN THE GAME FRAMES: SMOOTHER",
            "MOTION, A LITTLE MORE DELAY ON YOUR INPUT. 2X SHOWS TWICE",
            "THE FRAMES. 3X AND MORE NEED AN RTX 50 CARD (OR A MOD).",
        ],
        "VICTORY_MENU_RES" => [
            "THE SIZE THE GAME DRAWS AT AS A SERIES X. SMALLER IS",
            "FASTER. 1080P TO 1440P: DRAWN AT 1080P, SHOWN AT 1440P.",
            "WIDE PICTURES: 32:9 AND 21:9. APPLIES AT THE NEXT START.",
        ],
        "VICTORY_HDR" => [
            "HDR10 OUTPUT. NEEDS WINDOWS HDR ON. THE SWAP CHAIN'S",
            "FORMAT IS FIXED AT THE START: APPLIES AT THE NEXT START.",
            "",
        ],
        "VICTORY_HDR_WHITE" => [
            "THE LEVEL THE INTERFACE, INTRO VIDEOS AND F1/F3 TEXT SIT",
            "AT IN HDR, IN NITS. APPLIES AT THE NEXT START.",
            "",
        ],
        "VICTORY_UI_LETTERBOX" => [
            "ON A WIDE PICTURE: THE INTERFACE KEEPS A 16:9 SHAPE IN",
            "THE MIDDLE, OR STRETCHES ACROSS THE WHOLE PICTURE.",
            "",
        ],
        "VICTORY_DLSS_RR" => [
            "DLSS RAY RECONSTRUCTION: ITS PLUGIN LOADS AND REPORTS, IT",
            "DOES NOT DRAW YET. SUPER RESOLUTION STILL UPSCALES.",
            "NEEDS DLSS ON.",
        ],
        "VICTORY_RT_NATIVE" => [
            "THE RAY TRACING BUILDER, WITH THE GAME'S CALLS OF IT SENT",
            "THROUGH OUR OWN MODULE. UNTESTED.",
            "",
        ],
        "VICTORY_REFLEX" => [
            "NVIDIA REFLEX: LESS DELAY BETWEEN YOUR INPUT AND THE",
            "PICTURE. NEEDS DLSS OR FRAME GENERATION ON. UNTESTED.",
            "",
        ],
        "VICTORY_MENU_FPS" => [
            "THE MOST FRAMES A SECOND SHOWN. 30 IS WHAT THE GAME RUNS",
            "AT ON THE CONSOLE. A CAP KEEPS FRAMES EVEN AND THE CARD",
            "COOLER. NONE: AS MANY AS THE PC MAKES.",
        ],
        "VICTORY_FPS_LINE" => [
            "THE LINE AT THE TOP OF THE SCREEN WITH THE FRAME RATE",
            "AND THE TIME EACH FRAME TAKES.",
            "",
        ],
        "VICTORY_PANEL" => [
            "A PANEL OF NUMBERS: FRAME TIMES, CARD AND MEMORY USE,",
            "WHAT WAS SKIPPED OR IS WAITED FOR. F3 TURNS IT ON OR",
            "OFF WHILE YOU PLAY.",
        ],
        "VICTORY_FULLSCREEN" => [
            "ON: THE GAME FILLS THE SCREEN IN A WINDOW WITH NO BORDER.",
            "OFF: A NORMAL WINDOW YOU CAN MOVE AND RESIZE.",
            "",
        ],
        "VICTORY_MOUSE_CAPTURE" => [
            "ON: THE MOUSE STAYS IN THE GAME WINDOW AND ITS POINTER",
            "IS HIDDEN WHILE YOU PLAY. OFF: THE POINTER STAYS FREE.",
            "",
        ],
        "VICTORY_IME_ENGLISH" => [
            "ON: AN ENGLISH KEYBOARD LAYOUT IS USED IN THE GAME",
            "WINDOW, SO ANOTHER LANGUAGE INPUT DOES NOT TAKE THE KEYS.",
            "",
        ],
        "VICTORY_MENU_CONSOLE" => [
            "WHICH CONSOLE THE GAME RUNS AS. SERIES X: MORE DETAIL AT",
            "A BIGGER SIZE. SERIES S: LESS DETAIL, SMALLER, FASTER ON",
            "SMALLER CARDS.",
        ],
        "VICTORY_DLSS_PRESET" => [
            "THE DLSS MODEL THAT UPSCALES. DEFAULT: THE ONE THE GAME",
            "SHIPS WITH. AUTO: WHAT NVIDIA ADVISES FOR THE DLSS MODE.",
            "OR PICK ONE YOURSELF.",
        ],
        "VICTORY_AMBIENT" => [
            "LIGHT FOR PLACES THE GAME LIGHTS WITH ITS RAY TRACING,",
            "MADE WITHOUT IT. HIGHER IS BRIGHTER IN SHADE.",
            "OFF: NONE, SO ROOMS AND SHADOWS ARE DARKER.",
        ],
        "VICTORY_PROBE_NEUTRAL" => [
            "ON: PLAIN GRAY LIGHT WHERE THE LIGHT ESTIMATE HAS NONE,",
            "IN PLACE OF A COLOURED CAST. NO EFFECT WITH RAY TRACING",
            "ON OR LIGHT ESTIMATE OFF.",
        ],
        "VICTORY_AMBIENT_SPECULAR" => [
            "ON: REFLECTIONS GET A STAND-IN FOR WHAT THEY WOULD SHOW,",
            "IN PLACE OF THE SKY. IT CAN TAKE ODD COLOURS: OFF IF",
            "REFLECTIONS LOOK WRONG.",
        ],
        "VICTORY_AMBIENT_AIR" => [
            "THE MOST LIGHT THE FOG AND HAZE MAY HAVE. LOWER KEEPS",
            "FOG FROM GLOWING TOO BRIGHT. NONE: AS THE GAME MAKES IT.",
            "",
        ],
        "VICTORY_BVH_BUILDER" => [
            "THE RAY TRACING OF THE GAME: LIGHT, SHADOWS, REFLECTIONS.",
            "LOOKS BEST, BUT SLOWER, AND IT NEEDS MORE CARD MEMORY.",
            "OFF: LIGHT ESTIMATE STANDS IN.",
        ],
        "VICTORY_LEAVE_OUT" => [
            "LEFT OUT: TWO STEPS OF THE GAME ARE SKIPPED, THE FACE",
            "RELOCATION AND THE HEAT HAZE. FASTER, AND THEY BROKE THE",
            "PICTURE ON SOME CARDS. RUN: THE GAME DOES BOTH.",
        ],
        "VICTORY_EARLY_DEPTH" => [
            "ON: PIXELS HIDDEN BEHIND OTHERS ARE DROPPED BEFORE THEY",
            "ARE COLOURED, AS ON THE CONSOLE. FASTER. OFF IS FOR",
            "TESTS.",
        ],
        "VICTORY_WC_NO_BACK" => [
            "ON: WHAT SHADERS WRITE INTO BIG BUFFERS STAYS ON THE",
            "CARD, NOT COPIED BACK TO THE PC EACH FRAME. FASTER.",
            "OFF ONLY TO TEST A MISSING PART OF THE PICTURE.",
        ],
        "VICTORY_SOFT_VIEWS" => [
            "ON: MEMORY THE GAME MAPS TWICE IS KEPT AS COPIES, NOT",
            "AS WINDOWS VIEWS, WHICH FROZE THE GAME AT CUTS.",
            "",
        ],
        "VICTORY_TEXTURE_NO_WAIT" => [
            "ON: A TEXTURE STILL LOADING IS SHOWN WITH WHAT IS THERE,",
            "NOT WAITED FOR. FEWER STALLS, A BLURRY TEXTURE FOR A",
            "MOMENT.",
        ],
        "VICTORY_SHADOW_LIFT" => [
            "BRIGHTENS DARK SCENE PIXELS BEFORE THE INTERFACE.",
            "0% IS OFF, 100% IS THE MAXIMUM GRAY LIFT.",
            "APPLIES LIVE AND SAVES WITHOUT RESTARTING.",
        ],
        "VICTORY_PAINTED_EVERY" => [
            "TEXTURES THE GAME PAINTS AGAIN WITHOUT SAYING SO ARE",
            "LOOKED AT THIS OFTEN. OFTENER SHOWS CHANGES SOONER,",
            "BUT COSTS TIME. OFF: THE USUAL CHECKS.",
        ],
        "VICTORY_RELAY" => [
            "SENDS THE DRAWING OF THE GAME TO THE CARD FROM A THREAD",
            "OF OURS. HIGHER STAGES ARE FASTER, AND MAY SHOW BROKEN",
            "TRIANGLES ON SOME PCS: LOWER IT IF THEY DO.",
        ],
        "VICTORY_CARD_STEPS" => [
            "STEPS THAT WAITED FOR THE CARD ON THE CPU ARE DONE ON THE",
            "CARD IN ORDER. HIGHER STAGES ARE FASTER: LOWER IT IF",
            "THE PICTURE BREAKS.",
        ],
        "VICTORY_PLACED_FILLS" => [
            "ON: A FILL THAT READS WHAT A COPY JUST WROTE TAKES IT",
            "FROM THE CARD, NOT AFTER A WAIT. FASTER ON SOME PCS.",
            "",
        ],
        "VICTORY_NARROW_BARRIERS" => [
            "ON: THE WAITS BETWEEN GPU WORK COVER ONLY WHAT IS USED,",
            "NOT EVERYTHING. CAN BE FASTER. A TEST: OFF IF THE",
            "PICTURE BREAKS.",
        ],
        "VICTORY_INDIRECT_BATCH" => [
            "DRAWS THE GAME HAS THE CARD WORK OUT ARE SENT IN BATCHES.",
            "HIGHER STAGES BATCH MORE: FASTER. LOWER IT IF PARTS OF",
            "THE PICTURE GO MISSING.",
        ],
        "VICTORY_CARD_BUFFERS_MIN_KB" => [
            "THE SMALLEST GAME BUFFER CHECKED FOR CHANGES ON THE CARD",
            "IN PLACE OF THE CPU. 64 CHECKS MORE OF THEM THERE: LESS",
            "CPU TIME, MORE CARD MEMORY.",
        ],
        "VICTORY_PORT_CONSTANTS" => [
            "ON: THE SMALL GRAPHICS HEAP OF THE GAME LIVES IN CARD",
            "MEMORY IN PLACE, NOT AS COPIES. A TEST: OFF IF THE",
            "PICTURE BREAKS.",
        ],
        "VICTORY_THIN" => [
            "ON: THE DRAWING CALLS OF THE GAME ARE RECORDED ON OUR",
            "THREADS. USUALLY FASTER. FRAME GENERATION NEEDS IT, OR",
            "ASYNC SUBMIT.",
        ],
        "VICTORY_JOIN_PARTS" => [
            "HOW MANY PARTS OF THE GAME WORK ARE SENT TO THE CARD AS",
            "ONE. 8 SENDS FEWER, BIGGER PIECES: LESS CPU TIME.",
            "",
        ],
        "VICTORY_ASYNC_SUBMIT" => [
            "ON: WORK FOR THE CARD IS SENT FROM A THREAD OF OURS, IN",
            "ORDER. LETS FRAME GENERATION RUN WITH THIN LISTS OFF.",
            "",
        ],
        _ => [""; 3],
    }
}

/// What the action lines do, by the line's place among the actions.
pub(super) const SAVE_RESTART: [&str; 3] = [
    "SAVES THESE SETTINGS AND STARTS THE GAME AGAIN WITH THEM.",
    "PROGRESS SINCE YOUR LAST GAME SAVE IS LOST.",
    "",
];
pub(super) const SAVE_NEXT: [&str; 3] = [
    "SAVES THESE SETTINGS FOR THE NEXT START. EACH CHANGE IS",
    "SAVED AS YOU MAKE IT TOO: THIS ONLY MAKES SURE.",
    "",
];
pub(super) const RESET: [&str; 3] = [
    "DELETES YOUR SAVED SETTINGS: THE LAUNCHER DEFAULTS COME",
    "BACK AT THE NEXT START. YOUR GAME SAVES ARE KEPT.",
    "",
];
pub(super) const CLOSE: [&str; 3] = [
    "CLOSES THIS MENU. CHANGES ARE SAVED AS YOU MAKE THEM.",
    "",
    "",
];
pub(super) const SAVE_QUIT: [&str; 3] = [
    "SAVES THESE SETTINGS AND CLOSES THE GAME.",
    "PROGRESS SINCE YOUR LAST GAME SAVE IS LOST.",
    "",
];
/// CLEAR SHADER CACHE. The first start after a clear may draw without parts of the picture
/// (pipelines not made yet, as on a fresh install); the next start has them.
pub(super) const CLEAR: [&str; 3] = [
    "DELETES THE SHADERS AND PIPELINES MADE SO FAR, AT THE NEXT",
    "START. THE FIRST START AFTER IT MAY MISS PARTS OF THE PICTURE:",
    "START ONCE MORE. SAVES ARE KEPT.",
];
/// The key lines of the keyboard's stand-in pad.
pub(super) const KEY: [&str; 3] = [
    "ENTER, THEN THE KEY TO PUT ON THIS CONTROL. ESC KEEPS THE",
    "OLD ONE. LEFT/RIGHT PUTS THE DEFAULT BACK. APPLIES AT ONCE.",
    "",
];
