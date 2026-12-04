//! Декодирование WebP через Windows Imaging Component (WIC).
//!
//! WIC — это COM, поэтому интерфейсы вызываются вручную через vtable.
//! Сторонних библиотек нет: если в системе установлено расширение изображений
//! WebP, Windows сама предоставит подходящий декодер.

use std::ffi::c_void;

use crate::win32::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    CLSID_WICImagingFactory, COINIT_MULTITHREADED, GUID, GUID_WICPixelFormat32bppBGRA,
    IID_IWICImagingFactory, S_FALSE, S_OK, SHCreateMemStream, WICRect, WIC_BITMAP_DITHER_NONE,
    WIC_BITMAP_PALETTE_CUSTOM, WIC_DECODE_METADATA_CACHE_ON_LOAD,
};

/// Первый кадр WebP в 32bpp BGRA (stride = width * 4).
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Владелец COM-указателя: `Release` вызывается ровно один раз, в том числе
/// при выходе по ошибке.
struct ComPtr(*mut c_void);

impl ComPtr {
    fn null() -> ComPtr {
        ComPtr(std::ptr::null_mut())
    }

    fn is_null(&self) -> bool {
        self.0.is_null()
    }

    fn out(&mut self) -> *mut *mut c_void {
        &mut self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null() {
                // IUnknown::Release — третий слот vtable.
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*vtbl(self.0).add(2));
                release(self.0);
            }
        }
    }
}

/// Раскодировать первый кадр WebP в BGRA. Вызывать из рабочего потока.
pub fn decode_webp(bytes: &[u8], max_pixels: u64) -> Result<DecodedImage, String> {
    if bytes.is_empty() {
        return Err("Пустой файл".into());
    }
    // WIC требует инициализированного COM. `OleInitialize` в main.rs относится
    // только к UI-потоку, а git читается в отдельном потоке. RPC_E_CHANGED_MODE
    // означает, что COM уже инициализирован в другом apartment: работать можно,
    // но парный CoUninitialize делать нельзя.
    let hr = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_MULTITHREADED) };
    let uninit = hr == S_OK || hr == S_FALSE;
    let result = decode_inner(bytes, max_pixels);
    if uninit {
        unsafe { CoUninitialize() };
    }
    result
}

fn decode_inner(bytes: &[u8], max_pixels: u64) -> Result<DecodedImage, String> {
    unsafe {
        let stream = ComPtr(SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32));
        if stream.is_null() {
            return Err("Не удалось открыть поток изображения".into());
        }

        let mut factory = ComPtr::null();
        let hr = CoCreateInstance(
            &CLSID_WICImagingFactory,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IWICImagingFactory,
            factory.out(),
        );
        if hr != S_OK || factory.is_null() {
            return Err(webp_unsupported());
        }

        // IWICImagingFactory::CreateDecoderFromStream — слот 4.
        type CreateDecoderFromStreamFn = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const GUID,
            u32,
            *mut *mut c_void,
        ) -> i32;
        let create_decoder: CreateDecoderFromStreamFn =
            std::mem::transmute(*vtbl(factory.0).add(4));
        let mut decoder = ComPtr::null();
        let hr = create_decoder(
            factory.0,
            stream.0,
            std::ptr::null(),
            WIC_DECODE_METADATA_CACHE_ON_LOAD,
            decoder.out(),
        );
        if hr != S_OK || decoder.is_null() {
            return Err(webp_unsupported());
        }

        // IWICBitmapDecoder::GetFrame — слот 13.
        type GetFrameFn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
        let get_frame: GetFrameFn = std::mem::transmute(*vtbl(decoder.0).add(13));
        let mut frame = ComPtr::null();
        if get_frame(decoder.0, 0, frame.out()) != S_OK || frame.is_null() {
            return Err("Не удалось прочитать кадр WebP".into());
        }

        // IWICBitmapFrameDecode наследует IWICBitmapSource: GetSize — слот 3.
        type GetSizeFn = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32;
        let get_size: GetSizeFn = std::mem::transmute(*vtbl(frame.0).add(3));
        let (mut width, mut height) = (0u32, 0u32);
        if get_size(frame.0, &mut width, &mut height) != S_OK || width == 0 || height == 0 {
            return Err("Не удалось определить размеры WebP".into());
        }
        if width as u64 * height as u64 > max_pixels {
            return Err("Слишком большое изображение".into());
        }

        // Приводим пиксели к BGRA — ровно тот формат, что ждёт scale_bgra.
        // IWICImagingFactory::CreateFormatConverter — слот 10.
        type CreateFormatConverterFn =
            unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
        let create_converter: CreateFormatConverterFn =
            std::mem::transmute(*vtbl(factory.0).add(10));
        let mut converter = ComPtr::null();
        if create_converter(factory.0, converter.out()) != S_OK || converter.is_null() {
            return Err("Не удалось подготовить WebP".into());
        }

        // IWICFormatConverter::Initialize — слот 8.
        type InitializeFn = unsafe extern "system" fn(
            *mut c_void,
            *mut c_void,
            *const GUID,
            u32,
            *mut c_void,
            f64,
            u32,
        ) -> i32;
        let initialize: InitializeFn = std::mem::transmute(*vtbl(converter.0).add(8));
        let hr = initialize(
            converter.0,
            frame.0,
            &GUID_WICPixelFormat32bppBGRA,
            WIC_BITMAP_DITHER_NONE,
            std::ptr::null_mut(),
            0.0,
            WIC_BITMAP_PALETTE_CUSTOM,
        );
        if hr != S_OK {
            return Err("Не удалось преобразовать WebP в BGRA".into());
        }

        let stride = match width.checked_mul(4) {
            Some(v) => v,
            None => return Err("Слишком большое изображение".into()),
        };
        let len = match stride.checked_mul(height) {
            Some(v) => v,
            None => return Err("Слишком большое изображение".into()),
        };
        let mut pixels = vec![0u8; len as usize];

        // IWICBitmapSource::CopyPixels — слот 7; `null` вместо прямоугольника
        // означает всё изображение.
        type CopyPixelsFn =
            unsafe extern "system" fn(*mut c_void, *const WICRect, u32, u32, *mut u8) -> i32;
        let copy_pixels: CopyPixelsFn = std::mem::transmute(*vtbl(converter.0).add(7));
        let hr = copy_pixels(converter.0, std::ptr::null(), stride, len, pixels.as_mut_ptr());
        if hr != S_OK {
            return Err("Не удалось прочитать пиксели WebP".into());
        }

        Ok(DecodedImage { width, height, pixels })
    }
}

fn webp_unsupported() -> String {
    "WebP не поддерживается: установите расширение изображений WebP".into()
}

unsafe fn vtbl(ptr: *mut c_void) -> *const *const c_void {
    *(ptr as *const *const *const c_void)
}
