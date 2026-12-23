//! A CPU history graph, memory and memory-pressure bars and a disk ring, drawn as a template image in their own
//! menu-bar item, with a menu of the readings.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void};
use std::time::Instant;

use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, sel, AnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBezierPath, NSColor, NSImage, NSLineCapStyle, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSFileManager, NSFileSystemFreeSize, NSFileSystemSize, NSNumber, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer};

use crate::cg::dict_i64;
use crate::status::StatusHandler;

const SAMPLES: usize = 24;
const EVERY_SECS: f64 = 2.0;
const H: f64 = 16.0;
const CPU_W: f64 = SAMPLES as f64;
const CPU_RADIUS: f64 = 3.0;
const GAP: f64 = 3.0;
const MEM_X: f64 = CPU_W + GAP;
const MEM_W: f64 = 4.0;
const PRESSURE_X: f64 = MEM_X + MEM_W + 1.0;
const PRESSURE_W: f64 = 2.0;
const DISK_X: f64 = PRESSURE_X + PRESSURE_W + GAP;
const DISK_D: f64 = 12.0;
const DISK_LINE: f64 = 2.5;
const WIDTH: f64 = DISK_X + DISK_D;

// Flavors and the idle slot of the tick array, from <mach/host_info.h> and <mach/machine.h>.
// https://developer.apple.com/documentation/kernel/1502546-host_statistics
const HOST_CPU_LOAD_INFO: i32 = 3;
const HOST_VM_INFO64: i32 = 4;
const CPU_STATE_IDLE: usize = 2;

// The interface list with 64-bit counters, from <sys/sysctl.h>, <net/route.h> and <net/if_types.h>.
const NET_RT_IFLIST2: [i32; 6] = [4 /* CTL_NET */, 17 /* PF_ROUTE */, 0, 0, 6 /* NET_RT_IFLIST2 */, 0];
const RTM_IFINFO2: u8 = 0x12;
const IFT_ETHER: u8 = 0x06;
// Offsets into `if_msghdr2` (<net/if.h>), whose `if_data64` starts at byte 32.
const IFM_TYPE: usize = 3;
const IFI_TYPE: usize = 32;
const IFI_IBYTES: usize = 32 + 64;
const IFI_OBYTES: usize = 32 + 72;

/// `vm_statistics64` from <mach/vm_statistics.h>.
#[repr(C)]
#[derive(Default)]
struct VmStatistics64 {
    free_count: u32,
    active_count: u32,
    inactive_count: u32,
    wire_count: u32,
    zero_fill_count: u64,
    reactivations: u64,
    pageins: u64,
    pageouts: u64,
    faults: u64,
    cow_faults: u64,
    lookups: u64,
    hits: u64,
    purges: u64,
    purgeable_count: u32,
    speculative_count: u32,
    decompressions: u64,
    compressions: u64,
    swapins: u64,
    swapouts: u64,
    compressor_page_count: u32,
    throttled_count: u32,
    external_page_count: u32,
    internal_page_count: u32,
    total_uncompressed_pages_in_compressor: u64,
}

extern "C" {
    fn mach_host_self() -> u32;
    fn host_statistics(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    fn host_statistics64(host: u32, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    static vm_kernel_page_size: usize;
    fn sysctlbyname(name: *const c_char, oldp: *mut c_void, oldlenp: *mut usize, newp: *mut c_void, newlen: usize) -> i32;
    fn sysctl(name: *const i32, namelen: u32, oldp: *mut c_void, oldlenp: *mut usize, newp: *mut c_void, newlen: usize) -> i32;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingServices(main_port: u32, matching: *mut c_void, existing: *mut u32) -> i32;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IORegistryEntryCreateCFProperty(entry: u32, key: CFStringRef, allocator: *const c_void, options: u32) -> CFTypeRef;
    fn IOObjectRelease(object: u32) -> i32;
}

thread_local! {
    static STATS: RefCell<Option<Stats>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and StatsTimer holds no Rust Drop state.
    #[unsafe(super(NSObject))]
    #[name = "VaseStatsTimer"]
    struct StatsTimer;

    impl StatsTimer {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            STATS.with_borrow_mut(|stats| stats.as_mut().map(Stats::tick));
        }
    }
);

/// Add the graph to the menu bar, shown or hidden by `enabled`, and sample every `EVERY_SECS`.
pub fn install(mtm: MainThreadMarker, enabled: bool) {
    let stats = Stats::new(mtm);
    stats.item.setVisible(enabled);
    STATS.set(Some(stats));
    let target: Retained<StatsTimer> = unsafe { msg_send![super(StatsTimer::alloc().set_ivars(())), init] };
    // The timer keeps its target alive. Common modes include the one AppKit runs while a menu is open, so the readings
    // keep updating in the open menu.
    let timer = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(EVERY_SECS, &target, sel!(tick:), None, true) };
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
}

pub fn set_enabled(enabled: bool) {
    STATS.with_borrow(|stats| stats.as_ref().map(|stats| stats.item.setVisible(enabled)));
}

struct Stats {
    item: Retained<NSStatusItem>,
    lines: Lines,
    mtm: MainThreadMarker,
    host: u32,
    memsize: u64,
    ticks: [u32; 4],
    cpu: VecDeque<f64>,
    /// When the network and disk counters below were read.
    sampled: Instant,
    network: (u32, u32),
    disk_io: (u64, u64),
    /// Bytes per second over the last sample, as (in, out) and (read, write); `None` before the first one.
    rates: Option<((f64, f64), (f64, f64))>,
}

/// The menu lines that show the readings.
struct Lines {
    cpu: Retained<NSMenuItem>,
    memory: Retained<NSMenuItem>,
    pressure: Retained<NSMenuItem>,
    disk: Retained<NSMenuItem>,
    network: Retained<NSMenuItem>,
    disk_io: Retained<NSMenuItem>,
}

impl Stats {
    fn new(mtm: MainThreadMarker) -> Stats {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let lines = Lines { cpu: line(mtm), memory: line(mtm), pressure: line(mtm), disk: line(mtm), network: line(mtm), disk_io: line(mtm) };
        let handler = StatusHandler::new();
        let monitor =
            unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str("Open Activity Monitor"), Some(sel!(openActivityMonitor:)), &NSString::from_str("")) };
        unsafe { monitor.setTarget(Some(&*handler)) };
        // The menu item's target is a weak reference, so keep the handler alive for the program's lifetime.
        std::mem::forget(handler);
        let menu = NSMenu::new(mtm);
        // No responder chain validates these items, so keep AppKit from disabling them.
        menu.setAutoenablesItems(false);
        for line in [&lines.cpu, &lines.memory, &lines.pressure, &lines.disk] {
            menu.addItem(line);
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&lines.network);
        menu.addItem(&lines.disk_io);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&monitor);
        item.setMenu(Some(&menu));
        // `mach_host_self` adds a port reference on each call, so take it once.
        let host = unsafe { mach_host_self() };
        let mut stats = Stats {
            item,
            lines,
            mtm,
            host,
            memsize: memsize(),
            ticks: [0; 4],
            cpu: VecDeque::with_capacity(SAMPLES),
            sampled: Instant::now(),
            network: network_bytes(),
            disk_io: disk_bytes(),
            rates: None,
        };
        stats.ticks = stats.cpu_ticks().unwrap_or_default();
        stats.draw();
        stats
    }

    /// Take a sample and redraw.
    fn tick(&mut self) {
        if !self.item.isVisible() {
            return;
        }
        let Some(ticks) = self.cpu_ticks() else { return };
        if self.cpu.len() == SAMPLES {
            self.cpu.pop_front();
        }
        self.cpu.push_back(busy(self.ticks, ticks));
        self.ticks = ticks;

        let now = Instant::now();
        let secs = now.duration_since(self.sampled).as_secs_f64();
        let (network, disk_io) = (network_bytes(), disk_bytes());
        let moved = (u64::from(network.0.wrapping_sub(self.network.0)), u64::from(network.1.wrapping_sub(self.network.1)));
        // A disk counter that drops (a disk was ejected) counts as no traffic.
        let transferred = (disk_io.0.saturating_sub(self.disk_io.0), disk_io.1.saturating_sub(self.disk_io.1));
        self.rates = Some((per_sec(moved, secs), per_sec(transferred, secs)));
        (self.sampled, self.network, self.disk_io) = (now, network, disk_io);
        self.draw();
    }

    /// Cumulative user, system, idle and nice ticks across every core.
    fn cpu_ticks(&self) -> Option<[u32; 4]> {
        let mut ticks = [0u32; 4];
        let mut count = 4;
        (unsafe { host_statistics(self.host, HOST_CPU_LOAD_INFO, ticks.as_mut_ptr().cast(), &mut count) } == 0).then_some(ticks)
    }

    /// Bytes in use, counted as Activity Monitor counts "Memory Used": app memory, wired, and compressed.
    fn memory_used(&self) -> u64 {
        let mut vm = VmStatistics64::default();
        let mut count = (size_of::<VmStatistics64>() / size_of::<i32>()) as u32;
        if unsafe { host_statistics64(self.host, HOST_VM_INFO64, (&mut vm as *mut VmStatistics64).cast(), &mut count) } != 0 {
            return 0;
        }
        let app = vm.internal_page_count.saturating_sub(vm.purgeable_count);
        let pages = u64::from(app) + u64::from(vm.wire_count) + u64::from(vm.compressor_page_count);
        pages * unsafe { vm_kernel_page_size } as u64
    }

    // lockFocus is deprecated for resolution independence, like the vase icon in `status`; it draws sharp enough for
    // solid bars.
    #[allow(deprecated)]
    fn draw(&self) {
        let used = self.memory_used();
        let memory = if self.memsize == 0 { 0.0 } else { used as f64 / self.memsize as f64 };
        let (pressure, disk) = (memory_pressure(), disk_usage());
        let set = |line: &NSMenuItem, text: String| line.setTitle(&NSString::from_str(&text));
        set(&self.lines.cpu, self.cpu.back().map_or("CPU –".into(), |busy| format!("CPU {:.0}%", busy * 100.0)));
        set(&self.lines.memory, format!("Memory usage {:.0}%", memory * 100.0));
        set(&self.lines.pressure, format!("Memory pressure {:.0}%", pressure * 100.0));
        set(&self.lines.disk, format!("Disk usage {:.0}%", disk * 100.0));
        let (network, disk_io) = match self.rates {
            Some(((down, up), (read, write))) => (format!("Network ↓ {}  ↑ {}", rate(down), rate(up)), format!("Disk ↓ {}  ↑ {}", rate(read), rate(write))),
            None => ("Network –".into(), "Disk –".into()),
        };
        set(&self.lines.network, network);
        set(&self.lines.disk_io, disk_io);

        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(WIDTH, H));
        image.lockFocus();
        // A template image keeps only alpha, so the faint tracks and the solid fills read as two tints of the menu bar.
        NSColor::colorWithWhite_alpha(0.0, 0.25).set();
        let cpu_track = rounded(rect(0.0, CPU_W, 1.0), CPU_RADIUS);
        cpu_track.fill();
        for (x, w) in [(MEM_X, MEM_W), (PRESSURE_X, PRESSURE_W)] {
            pill(x, w, 1.0).fill();
        }
        ring(1.0).stroke();
        NSColor::blackColor().set();
        for (x, w, share) in [(MEM_X, MEM_W, memory), (PRESSURE_X, PRESSURE_W, pressure)] {
            pill(x, w, share).fill();
        }
        if disk > 0.0 {
            ring(disk).stroke();
        }
        // The CPU bars go last, since the clip that rounds their outer corners stays set until unlockFocus.
        cpu_track.addClip();
        // The newest sample sits at the right edge.
        let first = CPU_W - self.cpu.len() as f64;
        for (i, busy) in self.cpu.iter().enumerate() {
            NSBezierPath::fillRect(rect(first + i as f64, 1.0, *busy));
        }
        image.unlockFocus();
        image.setTemplate(true);
        if let Some(button) = self.item.button(self.mtm) {
            button.setImage(Some(&image));
        }
    }
}

/// The busy share of CPU time between two tick snapshots. Ticks are 32-bit counters, so they can wrap.
fn busy(before: [u32; 4], after: [u32; 4]) -> f64 {
    let delta: Vec<u64> = before.iter().zip(after).map(|(b, a)| u64::from(a.wrapping_sub(*b))).collect();
    let total: u64 = delta.iter().sum();
    if total == 0 {
        return 0.0;
    }
    1.0 - delta[CPU_STATE_IDLE] as f64 / total as f64
}

/// A menu line that shows a reading and does nothing when chosen.
fn line(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(""), None, &NSString::from_str("")) };
    item.setEnabled(true);
    item
}

fn rounded(rect: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius)
}

/// The disk gauge: an arc that runs clockwise from the top for `share` of a full turn.
fn ring(share: f64) -> Retained<NSBezierPath> {
    let center = NSPoint::new(DISK_X + DISK_D / 2.0, H / 2.0);
    let path = NSBezierPath::bezierPath();
    // AppKit angles are in degrees, counterclockwise from the positive x axis.
    path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(center, (DISK_D - DISK_LINE) / 2.0, 90.0, 90.0 - 360.0 * share.clamp(0.0, 1.0), true);
    path.setLineWidth(DISK_LINE);
    // Butt caps end the arc on its angle: round caps would add half the line width at each end, about 15 degrees on a
    // ring this small.
    path.setLineCapStyle(NSLineCapStyle::Butt);
    path
}

/// A bar `w` wide from the bottom, filled to `share` of the height, with fully rounded ends.
fn pill(x: f64, w: f64, share: f64) -> Retained<NSBezierPath> {
    let bar = rect(x, w, share);
    // Keep a short fill round too: a radius above half the height would bulge out of the bar.
    rounded(bar, (w / 2.0).min(bar.size.height / 2.0))
}

/// A bar `w` wide from the bottom, filled to `share` of the height.
fn rect(x: f64, w: f64, share: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, 0.0), NSSize::new(w, share.clamp(0.0, 1.0) * H))
}

/// How short the system is of memory, from 0 (no pressure) to 1. The kernel reports the free share that its memory
/// pressure is measured against.
fn memory_pressure() -> f64 {
    let mut free = 100i32;
    let mut len = size_of::<i32>();
    unsafe { sysctlbyname(c"kern.memorystatus_level".as_ptr(), (&mut free as *mut i32).cast(), &mut len, std::ptr::null_mut(), 0) };
    1.0 - f64::from(free.clamp(0, 100)) / 100.0
}

/// Physical memory in bytes.
fn memsize() -> u64 {
    let mut bytes = 0u64;
    let mut len = size_of::<u64>();
    unsafe { sysctlbyname(c"hw.memsize".as_ptr(), (&mut bytes as *mut u64).cast(), &mut len, std::ptr::null_mut(), 0) };
    bytes
}

/// Two byte counts over `secs`, as bytes per second.
fn per_sec(bytes: (u64, u64), secs: f64) -> (f64, f64) {
    if secs <= 0.0 {
        return (0.0, 0.0);
    }
    (bytes.0 as f64 / secs, bytes.1 as f64 / secs)
}

/// A byte rate in decimal units.
fn rate(bytes_per_sec: f64) -> String {
    match bytes_per_sec {
        b if b >= 1e9 => format!("{:.1} GB/s", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB/s", b / 1e6),
        b if b >= 1e3 => format!("{:.0} KB/s", b / 1e3),
        b => format!("{b:.0} B/s"),
    }
}

/// The used share of the startup disk. APFS volumes share their container, so this counts every volume in it.
fn disk_usage() -> f64 {
    let Ok(attributes) = NSFileManager::defaultManager().attributesOfFileSystemForPath_error(&NSString::from_str("/")) else { return 0.0 };
    let number = |key| attributes.objectForKey(key).and_then(|value| value.downcast::<NSNumber>().ok()).map_or(0, |n| n.unsignedLongLongValue());
    let (size, free) = unsafe { (number(NSFileSystemSize), number(NSFileSystemFreeSize)) };
    if size == 0 {
        return 0.0;
    }
    1.0 - free as f64 / size as f64
}

/// Bytes received and sent over the Ethernet-type interfaces (Wi-Fi and wired), as wrapping 32-bit counters. Loopback
/// and tunnels are left out, so VPN traffic is not counted twice.
fn network_bytes() -> (u32, u32) {
    let mut len = 0usize;
    if unsafe { sysctl(NET_RT_IFLIST2.as_ptr(), 6, std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) } != 0 {
        return (0, 0);
    }
    let mut buf = vec![0u8; len];
    if unsafe { sysctl(NET_RT_IFLIST2.as_ptr(), 6, buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) } != 0 {
        return (0, 0);
    }
    interface_bytes(&buf[..len])
}

/// Sum the byte counters of the Ethernet-type interfaces in a `NET_RT_IFLIST2` dump.
fn interface_bytes(mut dump: &[u8]) -> (u32, u32) {
    // The dump cuts each counter to its low 32 bits (`netstat -ib` shows the full count), so only the deltas between
    // two dumps mean anything, and only while less than 4 GB moves between them.
    let (mut received, mut sent) = (0u32, 0u32);
    while dump.len() >= 2 {
        let len = usize::from(u16::from_ne_bytes([dump[0], dump[1]]));
        if len == 0 || len > dump.len() {
            break;
        }
        let msg = &dump[..len];
        if len >= IFI_OBYTES + 8 && msg[IFM_TYPE] == RTM_IFINFO2 && msg[IFI_TYPE] == IFT_ETHER {
            received = received.wrapping_add(u64_at(msg, IFI_IBYTES) as u32);
            sent = sent.wrapping_add(u64_at(msg, IFI_OBYTES) as u32);
        }
        dump = &dump[len..];
    }
    (received, sent)
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_ne_bytes(bytes[at..at + 8].try_into().unwrap())
}

/// Bytes read and written since boot, over every block storage driver.
fn disk_bytes() -> (u64, u64) {
    let mut drivers = 0u32;
    // IOServiceGetMatchingServices consumes the matching dictionary. Port 0 is kIOMainPortDefault.
    if unsafe { IOServiceGetMatchingServices(0, IOServiceMatching(c"IOBlockStorageDriver".as_ptr()), &mut drivers) } != 0 {
        return (0, 0);
    }
    let key = CFString::from_static_string("Statistics");
    let (mut read, mut written) = (0, 0);
    loop {
        let driver = unsafe { IOIteratorNext(drivers) };
        if driver == 0 {
            break;
        }
        let statistics = unsafe { IORegistryEntryCreateCFProperty(driver, key.as_concrete_TypeRef(), std::ptr::null(), 0) };
        unsafe { IOObjectRelease(driver) };
        if statistics.is_null() {
            continue;
        }
        if let Some(statistics) = unsafe { CFType::wrap_under_create_rule(statistics) }.downcast::<CFDictionary>() {
            read += dict_i64(&statistics, "Bytes (Read)").unwrap_or(0) as u64;
            written += dict_i64(&statistics, "Bytes (Write)").unwrap_or(0) as u64;
        }
    }
    unsafe { IOObjectRelease(drivers) };
    (read, written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_is_the_non_idle_share_of_the_tick_delta() {
        assert_eq!(busy([10, 10, 100, 0], [40, 20, 160, 0]), 0.4);
        assert_eq!(busy([5, 5, 5, 5], [5, 5, 5, 5]), 0.0);
    }

    #[test]
    fn busy_survives_a_wrapped_counter() {
        assert_eq!(busy([u32::MAX, 0, u32::MAX - 9, 0], [9, 0, 0, 0]), 0.5);
    }

    #[test]
    fn the_struct_matches_the_kernel_count() {
        // HOST_VM_INFO64_COUNT is 38 integers.
        assert_eq!(size_of::<VmStatistics64>() / size_of::<i32>(), 38);
    }

    #[test]
    fn a_rate_picks_a_decimal_unit() {
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(80_400.0), "80 KB/s");
        assert_eq!(rate(1_260_000.0), "1.3 MB/s");
    }

    #[test]
    fn a_count_over_no_time_is_no_rate() {
        assert_eq!(per_sec((200, 100), 2.0), (100.0, 50.0));
        assert_eq!(per_sec((200, 100), 0.0), (0.0, 0.0));
    }

    #[test]
    fn only_ethernet_type_interfaces_count() {
        let message = |kind: u8, received: u64, sent: u64| {
            let mut m = vec![0u8; 160];
            m[..2].copy_from_slice(&160u16.to_ne_bytes());
            m[IFM_TYPE] = RTM_IFINFO2;
            m[IFI_TYPE] = kind;
            m[IFI_IBYTES..IFI_IBYTES + 8].copy_from_slice(&received.to_ne_bytes());
            m[IFI_OBYTES..IFI_OBYTES + 8].copy_from_slice(&sent.to_ne_bytes());
            m
        };
        let loopback = 0x18;
        let dump = [message(IFT_ETHER, 10, 20), message(loopback, 1000, 1000), message(IFT_ETHER, 1, 2)].concat();
        assert_eq!(interface_bytes(&dump), (11, 22));
    }
}
