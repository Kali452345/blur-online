use crate::room::Pcm;
use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn voice_open(capture: i32) -> *mut c_void;
    fn voice_close(io: *mut c_void);
    fn voice_read(io: *mut c_void, pcm: *mut i16, flush: i32) -> i32;
    fn voice_play(io: *mut c_void, pcm: *const i16);
    fn voice_running(io: *mut c_void) -> i32;
}

// The worker is the sole owner of the device. All slices passed to C have
// exactly 960 samples and the callback is joined before either FIFO is freed.
pub struct Device(NonNull<c_void>);
impl Device {
    pub fn open(capture: bool) -> Option<Self> {
        NonNull::new(unsafe { voice_open(capture as i32) }).map(Self)
    }
    pub fn read(&mut self, frame: &mut Pcm, flush: bool) -> bool {
        unsafe { voice_read(self.0.as_ptr(), frame.as_mut_ptr(), flush as i32) != 0 }
    }
    pub fn play(&mut self, frame: &Pcm) {
        unsafe { voice_play(self.0.as_ptr(), frame.as_ptr()) }
    }
    pub fn running(&self) -> bool {
        unsafe { voice_running(self.0.as_ptr()) != 0 }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        unsafe { voice_close(self.0.as_ptr()) }
    }
}
