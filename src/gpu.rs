//! Optional explicit Vulkan backend. Validate every transfer against the
//! original f64 inputs. No automatic substitution of a lower-precision path.
use crate::{emit, kernel::Kernel, language::Program};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::time::Instant;
use wgpu::*;

pub fn run(
    module: &Program,
    name: &str,
    kernel: &Kernel<'_>,
    input: &[[f64; 2]],
    profile: bool,
) -> Result<Value> {
    let shader = emit::wgsl(module, name)?;
    let mut pairs = Vec::with_capacity(input.len());
    for (i, pair) in input.iter().enumerate() {
        let narrow = pair.map(|x| x as f32);
        for j in 0..2 {
            let value = narrow[j];
            ensure!(
                value.is_finite()
                    && !value.is_subnormal()
                    && (pair[j] == 0. || value != 0.)
                    && kernel.domains[j].accepts(f64::from(value)),
                "row {i} outside f32 input range"
            );
        }
        pairs.push(narrow);
    }
    let (values, elapsed, info, reused) = (|| -> Result<_> {
        let mut slot = GPU
            .lock()
            .map_err(|_| anyhow::anyhow!("GPU cache poisoned"))?;
        let reuse = slot
            .as_ref()
            .is_some_and(|s| s.shader == shader && s.rows == pairs.len());
        if !reuse {
            *slot = Some(State::open(shader, pairs.len())?);
        }
        let state = slot.as_ref().unwrap();
        let stored = state.info.clone();
        match state.dispatch(&pairs) {
            Ok((v, t)) => Ok((v, t, stored, reuse)),
            Err(e) => {
                *slot = None;
                Err(e)
            }
        }
    })()?;
    ensure!(values.len() == input.len(), "incomplete GPU readback");
    let mut max_error = 0_f64;
    let mut exact = true;
    let function = module.function(name)?;
    for (i, (&value, [a, b])) in values.iter().zip(input).enumerate() {
        let cpu = kernel.operator.apply(*a, *b);
        let got = f64::from(value);
        exact &= cpu.to_bits() == got.to_bits();
        let error = if cpu == 0. {
            got.abs()
        } else {
            ((got - cpu) / cpu).abs()
        };
        ensure!(
            value.is_finite()
                && !value.is_subnormal()
                && kernel.output.accepts(got)
                && function.post(&[*a, *b], got)
                && (cpu != 0. || got == 0.)
                && error <= 8. * f64::from(f32::EPSILON),
            "row {i}: GPU {got} differs from f64 {cpu}"
        );
        max_error = max_error.max(error);
    }
    let mut report = json!({"mode":"gpu","precision":"f32","bit_exact":exact,"device":info.name,"kind":format!("{:?}",info.device_type),
        "gpu_reused":reused,"rows":values.len(),"max_relative_error":max_error,"transfer_dispatch_readback_ns":elapsed});
    if !profile {
        report["values"] = json!(values);
    }
    Ok(report)
}

struct State {
    shader: String,
    rows: usize,
    device: Device,
    queue: Queue,
    info: AdapterInfo,
    pipeline: ComputePipeline,
    data: Buffer,
    dest: Buffer,
    readback: Buffer,
    group: BindGroup,
    groups: u32,
}
// Device destruction uses driver thread-local state. Release it before TLS teardown.
static GPU: std::sync::Mutex<Option<State>> = std::sync::Mutex::new(None);
pub(crate) fn release() {
    if let Ok(mut slot) = GPU.lock() {
        slot.take();
    }
}
impl State {
    fn open(shader: String, rows: usize) -> Result<Self> {
        let instance = Instance::default();
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )?;
        let info = adapter.get_info();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))?;
        let groups = (rows as u32).div_ceil(64);
        ensure!(
            groups <= device.limits().max_compute_workgroups_per_dimension,
            "batch too large for device"
        );
        let shader_module = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(shader.as_str().into()),
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader_module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let bytes = (rows * 4) as u64;
        let buffer = |usage| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let dest = buffer(BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let readback = buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let data = device.create_buffer(&BufferDescriptor {
            label: None,
            size: bytes * 2,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: data.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: dest.as_entire_binding(),
                },
            ],
        });

        Ok(Self {
            shader,
            rows,
            device,
            queue,
            info,
            pipeline,
            data,
            dest,
            readback,
            group,
            groups,
        })
    }
    fn dispatch(&self, pairs: &[[f32; 2]]) -> Result<(Vec<f32>, u64)> {
        let Self {
            device,
            queue,
            pipeline,
            data,
            dest,
            readback,
            group,
            groups,
            ..
        } = self;
        let bytes = (pairs.len() * 4) as u64;
        let start = Instant::now();
        queue.write_buffer(data, 0, bytemuck::cast_slice(pairs));
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(*groups, 1, 1);
        }
        encoder.copy_buffer_to_buffer(dest, 0, readback, 0, bytes);
        queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.slice(..).map_async(MapMode::Read, move |r| {
            let _ = sender.send(r);
        });
        device.poll(PollType::wait_indefinitely())?;
        receiver.recv()??;
        let mapped = readback.slice(..).get_mapped_range()?;
        let elapsed = start.elapsed().as_nanos() as u64;
        let copy = bytemuck::try_cast_slice::<u8, f32>(&mapped).map(|v| v.to_vec());
        drop(mapped);
        readback.unmap();
        let values = copy.map_err(|_| anyhow::anyhow!("invalid readback alignment"))?;
        Ok((values, elapsed))
    }
}
