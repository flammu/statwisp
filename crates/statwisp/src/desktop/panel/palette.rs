pub(in crate::desktop) struct Palette {
    pub background: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub upload: u32,
    pub levels: [u32; 4],
    pub idle: u32,
    pub control: u32,
    pub hover: u32,
    pub selection: u32,
    pub danger: u32,
}

impl Palette {
    pub const CLASSIC: Self = Self {
        background: 0x0f1826,
        border: 0x344559,
        text: 0xf3f8ff,
        muted: 0xb1c1d5,
        accent: 0x64ecc1,
        upload: 0x92c0ff,
        levels: [0x64ecc1, 0xc6ed68, 0xffbc49, 0xff685c],
        idle: 0x293a4c,
        control: 0x253549,
        hover: 0x384f68,
        selection: 0x154338,
        danger: 0xffacac,
    };

    pub fn disabled_background(&self) -> u32 {
        (self.background & 0xfefefe) / 2 + (self.control & 0xfefefe) / 2
    }

    pub fn disabled_text(&self) -> u32 {
        (self.muted & 0xfefefe) / 2 + (self.border & 0xfefefe) / 2
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn for_taskbar(light: bool) -> Self {
        if !light {
            return Self::CLASSIC;
        }
        let levels = [0x008266, 0x547809, 0xb56500, 0xc42b1c];
        Self {
            text: 0x15191e,
            muted: 0x404955,
            idle: 0xc1c7cc,
            accent: levels[0],
            upload: 0x175fa9,
            levels,
            ..Self::CLASSIC
        }
    }

    pub fn segment(&self, index: u8, step: u8, lit: u8) -> u32 {
        match (index + step - 1).min(lit) {
            _ if index > lit => self.idle,
            10 => self.levels[3],
            8..=9 => self.levels[2],
            6..=7 => self.levels[1],
            _ => self.levels[0],
        }
    }
}
