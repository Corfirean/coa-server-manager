//! Windows Job Object and process priority helpers for controlled build cancellation.
//!
//! When a build process (`cmd -> cmake -> ninja -> cl.exe`) is attached to a Job Object configured with
//! `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, closing or terminating the job kills the entire process tree
//! immediately without leaving orphaned `cl.exe` processes running in the background.

use std::process::Child;

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *mut c_void, lp_name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            h_job: *mut c_void,
            job_object_info_class: u32,
            lp_job_object_info: *const c_void,
            cb_job_object_info_length: u32,
        ) -> i32;
        fn AssignProcessToJobObject(h_job: *mut c_void, h_process: *mut c_void) -> i32;
        fn TerminateJobObject(h_job: *mut c_void, exit_code: u32) -> i32;
        fn CloseHandle(h_object: *mut c_void) -> i32;
    }

    pub struct JobHandle(*mut c_void);

    // SAFETY: Windows kernel HANDLEs are thread-safe to transfer and close/terminate from another thread.
    unsafe impl Send for JobHandle {}
    unsafe impl Sync for JobHandle {}

    impl JobHandle {
        pub fn create_and_assign(child: &Child) -> Option<Self> {
            // SAFETY: Standard Win32 Job Object creation and assignment for `child` handle.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let mut info = JobObjectExtendedLimitInformation::default();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok_set = SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                    (&info as *const JobObjectExtendedLimitInformation).cast::<c_void>(),
                    std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
                );
                if ok_set == 0 {
                    CloseHandle(job);
                    return None;
                }
                let ok_assign = AssignProcessToJobObject(job, child.as_raw_handle().cast::<c_void>());
                if ok_assign == 0 {
                    // Best-effort: child may already have exited; close job and return None.
                    CloseHandle(job);
                    return None;
                }
                Some(Self(job))
            }
        }

        pub fn terminate(&self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is a valid Job Object handle owned by `Self`.
                unsafe {
                    TerminateJobObject(self.0, 1);
                }
            }
        }
    }

    impl Drop for JobHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is closed once on Drop.
                unsafe {
                    CloseHandle(self.0);
                }
                self.0 = std::ptr::null_mut();
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::process::Child;

    pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0;
    pub const CREATE_NO_WINDOW: u32 = 0;

    pub struct JobHandle;

    impl JobHandle {
        pub fn create_and_assign(_child: &Child) -> Option<Self> {
            None
        }

        pub fn terminate(&self) {}
    }
}

pub use imp::{JobHandle, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

pub fn attach_child_job(child: &Child) -> Option<JobHandle> {
    JobHandle::create_and_assign(child)
}
