use core::cell::UnsafeCell;

/// 单核静态可变单元（无锁、无 drop 语义）。
///
/// 契约：只在单核上使用；调用方保证同一时刻没有可重入的 `&mut` 别名，且中断在
/// 内核态被硬件屏蔽（异常入口）。它对应既有 x86 `prima_ostd::sync::StaticCell`
/// 的简化单核版本，不提供 SMP 或 panic 重入安全。
pub struct StaticCell<T> {
    value: UnsafeCell<T>,
}

unsafe impl<T: Sync> Sync for StaticCell<T> {}

impl<T> StaticCell<T> {
    pub const fn new(value: T) -> Self {
        Self {
            value: UnsafeCell::new(value),
        }
    }

    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        // SAFETY: 单核且调用方遵守无重入契约；只读访问。
        unsafe { f(&*self.value.get()) }
    }

    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        // SAFETY: 见类型契约；调用方保证不与其他访问重叠。
        unsafe { f(&mut *self.value.get()) }
    }

    /// 单元在内存中的物理/虚拟地址（身份映射期间二者相同）。
    pub fn addr(&self) -> u64 {
        self.value.get() as u64
    }
}
